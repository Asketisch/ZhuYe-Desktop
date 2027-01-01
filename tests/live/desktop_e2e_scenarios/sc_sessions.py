"""sessions 组场景：桌面独有的会话全生命周期、后台持续运行切走切回、跨进程重启。

重点验证 CLI `zhuye serve` 无法触达的桌面宿主行为：
- `session_lifecycle_full`: create / bind / list(壳过滤) / rename / fork /
  archive / unarchive / list_archived / replay / search / export / export_markdown /
  delete_session + generate_session_title;
- `background_session_switch`: 会话 A 运行期间绑定到会话 B（demote →
  `zhuye_session_event` 实时推送后台进度与结束），再绑定回会话 A（promote
  复用同一线程与 forwarder，无双发 delta、历史完整）；
- `cross_process_restart`: 关闭首个 `desktop_ipc_bridge`，同隔离 HOME 启动第二个
  `desktop_ipc_bridge`，验证重启后的历史上下文进入下一轮请求体（不以落盘文件代替）。
"""

from __future__ import annotations

import json
import os

import desktop_e2e_lib as lib


def _sid_of(entry: dict) -> str:
    return str(entry.get("session_id") or entry.get("sessionId") or entry.get("id") or "")


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


# ── 1) session_lifecycle_full ────────────────────────────────────────────────


def _run_session_lifecycle_full(cx: lib.DesktopCtx) -> None:
    env = cx.env()
    app = cx.session(env)
    sid1 = app.session_id
    assert sid1 is not None

    # 先创建一个空壳会话（只 create 不发消息），验证列表壳过滤。
    empty_sid = str(app.invoke("zhuye_create_session"))
    t1 = app.turn("请记住暗号：麒麟-2026。", timeout=cx.timeout())
    cx.checks.add("首会话回合正常结束", t1.completed, f"status={t1.status}")

    listed = app.invoke("zhuye_list_sessions", {"workspace": env.ws})
    ids = [_sid_of(s) for s in (listed or [])]
    cx.checks.add(
        "zhuye_list_sessions 收录已发消息会话并过滤未发消息空壳",
        sid1 in ids and empty_sid not in ids,
        f"ids={ids}, empty_sid={empty_sid}",
    )

    # AI 标题生成 + 手动改名（验证 custom name 优先级）
    ai_title = str(app.invoke("zhuye_generate_session_title", {"id": sid1, "force": True}))
    app.invoke("zhuye_rename_session", {"id": sid1, "newName": "桌面全链路主会话"})
    listed_after = app.invoke("zhuye_list_sessions", {"workspace": env.ws})
    matched = [s for s in (listed_after or []) if _sid_of(s) == sid1]
    cx.checks.add(
        "AI 标题生成与 zhuye_rename_session 生效",
        bool(ai_title.strip()) and bool(matched) and matched[0].get("title") == "桌面全链路主会话",
        f"ai_title={ai_title!r}, entry={matched[:1]}",
    )

    # Fork + 搜索 + 回放 + 导出 JSON/Markdown
    fork_sid = str(app.invoke("zhuye_fork_session", {"id": sid1, "branch": "分支演练"}))
    replay = app.invoke("zhuye_replay_session", {"id": fork_sid})
    search_hits = app.invoke("zhuye_search_sessions", {"query": "麒麟-2026", "limit": 10})
    export_json = str(app.invoke("zhuye_export_session", {"id": sid1}))
    export_md_res = app.invoke("zhuye_export_session_markdown", {"id": sid1})
    export_md_path = str(export_md_res.get("path") if isinstance(export_md_res, dict) else export_md_res)
    cx.checks.add(
        "fork / replay / search / export_json / export_markdown 全链通过",
        bool(replay)
        and any(_sid_of(h) in (sid1, fork_sid) for h in (search_hits or []))
        and os.path.isfile(export_json)
        and os.path.isfile(export_md_path),
        f"fork={fork_sid}, replay_len={len(replay or [])}, md={export_md_path}",
    )

    # Archive / Unarchive / Delete（先切到另一个会话再归档/反归档）
    sid2 = str(app.invoke("zhuye_create_session"))
    app.invoke("zhuye_bind_session", {"id": sid2})
    app.invoke("zhuye_archive_session", {"id": sid1})
    archived = app.invoke("zhuye_list_archived_sessions", {"workspace": env.ws})
    active_after_arch = app.invoke("zhuye_list_sessions", {"workspace": env.ws})
    arch_ok = any(_sid_of(s) == sid1 for s in (archived or [])) and all(
        _sid_of(s) != sid1 for s in (active_after_arch or [])
    )

    app.invoke("zhuye_unarchive_session", {"id": sid1})
    app.invoke("zhuye_delete_session", {"id": fork_sid})
    active_after_unarch = app.invoke("zhuye_list_sessions", {"workspace": env.ws})
    ids_final = [_sid_of(s) for s in (active_after_unarch or [])]
    cx.checks.add(
        "archive / list_archived / unarchive / delete_session 完整闭环",
        arch_ok and sid1 in ids_final and fork_sid not in ids_final,
        f"arch_ok={arch_ok}, ids_final={ids_final}",
    )


def _gw_session_lifecycle(_params: dict) -> list[dict]:
    return [
        _text("已记住暗号：麒麟-2026。"),
        _text("麒麟暗号会话"),  # 供 zhuye_generate_session_title 消费
    ]


SESSION_LIFECYCLE_FULL = lib.Scenario(
    "session_lifecycle_full",
    "会话全生命周期：create/bind/list/rename/AI标题/fork/replay/search/export/archive/delete",
    _run_session_lifecycle_full,
    effort="low",
    gateway_script=_gw_session_lifecycle,
)


# ── 2) background_session_switch ─────────────────────────────────────────────


def _run_background_session_switch(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int):
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        if "SESSION_B_PING" in blob:
            return [_text("会话 B 已独立回复。")]
        if "SESSION_A_AFTER_PROMOTE" in blob:
            return [_text("BG_PROMOTE_REPLY")]
        if "SESSION_A_SLOW" in blob:
            if any(m.get("role") == "tool" for m in msgs):
                return [_text("BG_A_DONE")]
            return [_tool("bash", {"command": "sleep 1.2 && echo bg-done"})]
        return [_text("ok")]

    env = cx.env(router_override=router if cx.gateway else None)
    app = cx.session(env)
    sid_a = app.session_id
    assert sid_a is not None

    # 1) 在会话 A 发起需要耗时 bash 的回合（full_access 免审批打断），tool_call_begin 后立刻切到会话 B（demote A 到后台）
    app.submit_user_input(
        "SESSION_A_SLOW: 请用 bash 执行 `sleep 1.2 && echo bg-done`，然后总结。",
        thread_settings={"approval_policy": "full_access"},
    )
    app.wait(lambda e: lib.etype(e) == "turn_started", cx.timeout(), what="A turn_started")
    if cx.gateway:
        app.wait(lambda e: lib.etype(e) == "tool_call_begin", cx.timeout(), what="A tool_call_begin")
    # full_access 下后台命令不得弹出审批卡。
    pending_appr = [e for e in app.events if lib.etype(e) == "approval_request"]
    cx.checks.add(
        "full_access 下会话 A 的 bash 免审批并完成",
        not pending_appr and "bash" in [
            lib._msg(e).get("tool_name") for e in app.events if lib.etype(e) == "tool_call_begin"
        ],
        f"approvals={len(pending_appr)}, tools={[lib._msg(e).get('tool_name') for e in app.events if lib.etype(e)=='tool_call_begin']}",
    )

    sid_b = str(app.invoke("zhuye_create_session"))
    bind_b = app.invoke("zhuye_bind_session", {"id": sid_b})
    cx.checks.add(
        "运行中从会话 A 切到会话 B（zhuye_bind_session 成功不取消 A）",
        isinstance(bind_b, dict) and "permission_mode" in bind_b,
        f"bind_b={bind_b}",
    )

    # 在会话 B 发一轮独立对话（不中断后台 A）
    tb = app.turn("SESSION_B_PING: 你好，这是会话 B。", timeout=cx.timeout())
    cx.checks.add("切走后新会话 B 独立回合正常完成", tb.completed, f"status={tb.status}")

    # 等待后台 A 在 zhuye_session_event 上推送 turn_complete（或已经在缓存里）
    bg_complete = app.wait_background(
        lambda p: p.get("session_id") == sid_a
        and (p.get("event") or {}).get("msg", {}).get("type") in ("turn_complete", "turn_aborted"),
        timeout=cx.timeout(),
        what="后台会话 A 终态",
    )
    bg_type = (bg_complete.get("event") or {}).get("msg", {}).get("type")
    cx.checks.add(
        "后台会话 A 持续运行并经 zhuye_session_event 推送终态",
        bg_type == "turn_complete",
        f"bg_event={bg_type}",
    )

    # 切回会话 A（promote 复用同一线程与 forwarder），验证不双发 delta（promote_does_not_start_second_forwarder 实机形态）
    app.invoke("zhuye_bind_session", {"id": sid_a})
    t_promote = app.turn("SESSION_A_AFTER_PROMOTE: 请只回复 BG_PROMOTE_REPLY。", timeout=cx.timeout())
    delta_count = sum(
        1
        for e in t_promote.events
        if lib.etype(e) in ("agent_message_delta", "agent_message")
    )
    exact_once = (
        t_promote.final_text.count("BG_PROMOTE_REPLY") == 1
        if cx.gateway
        else (t_promote.completed and delta_count >= 1)
    )
    cx.checks.add(
        "切回会话 A promote 后无事件双发且正常完成",
        t_promote.completed and exact_once,
        f"final={t_promote.final_text!r}, events={delta_count}",
    )


BACKGROUND_SESSION_SWITCH = lib.Scenario(
    "background_session_switch",
    "桌面独有：运行中会话 demote 后台持续运行（zhuye_session_event）→ 切回 promote 不双发",
    _run_background_session_switch,
    effort="low",
)


# ── 3) cross_process_restart ─────────────────────────────────────────────────


def _run_cross_process_restart(cx: lib.DesktopCtx) -> None:
    env = cx.env()
    # 进程 1：建会话并写入跨进程暗号。
    app1 = cx.session(env, label="proc1")
    sid = app1.session_id
    assert sid is not None
    t1 = app1.turn("第一轮：请牢记跨进程暗号「朱雀-8848」。", timeout=cx.timeout())
    cx.checks.add("进程 1 会话首轮成功落盘", t1.completed, f"status={t1.status}")
    app1.close()

    # 进程 2：使用同一个隔离 HOME 启动全新 desktop_ipc_bridge，绑定历史 sid 并验证历史与新请求
    app2 = cx.session(env, resume=sid, label="proc2")
    t2 = app2.turn("第二轮：刚才的暗号是什么？", timeout=cx.timeout())
    # 只看本轮请求体：暗号必须出现在重启前的历史用户消息里，不能靠落盘文件或本轮提问过关。
    prior_users = [
        text for text in lib.echo_user_texts(t2.text) if "第二轮：刚才的暗号是什么？" not in text
    ]
    prior_blob = " ".join(prior_users)
    cx.checks.add(
        "进程 2 重启后下一轮请求体带上跨进程暗号",
        t2.completed and "朱雀-8848" in prior_blob,
        f"prior_users={prior_blob[:240]!r}, status={t2.status}",
    )


def _gw_restart(_params: dict) -> list[dict]:
    return [
        _text("已记住：朱雀-8848。"),
        {"type": "request_echo"},
    ]


CROSS_PROCESS_RESTART = lib.Scenario(
    "cross_process_restart",
    "桌面独有：跨 desktop_ipc_bridge 进程重启后绑定历史会话恢复上下文",
    _run_cross_process_restart,
    effort="low",
    gateway_script=_gw_restart,
)
