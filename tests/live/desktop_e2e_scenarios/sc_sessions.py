"""sessions 组场景：桌面独有的会话全生命周期、后台持续运行切走切回、跨进程重启。

重点验证 CLI `zhuye serve` 无法触达的桌面宿主行为：
- `session_lifecycle_full`: create / bind / list(壳过滤) / rename / fork /
  archive / unarchive / list_archived / replay / search / export / export_markdown /
  delete_session + generate_session_title；
- `background_session_switch`: 会话 A 挂在网关闸门时绑定到会话 B，B 完成后调用
  `switch_active_group` 热切模型组并由真实请求核对模型名，再放行 A、切回 A（promote
  复用同一线程与 forwarder，无双发 delta、历史完整）；
- `cross_process_restart`: 关闭首个 `desktop_ipc_bridge`，同隔离 HOME 启动第二个
  `desktop_ipc_bridge`，以**第二进程实际发出的模型请求**和**新增 rollout 记录**举证历史恢复；
  随机标识只出现在首轮用户历史，脚本固定回复不复述，另起空白会话做负对照。
"""

from __future__ import annotations

import json
import os
import secrets

import desktop_e2e_lib as lib


def _sid_of(entry: dict) -> str:
    return str(entry.get("session_id") or entry.get("sessionId") or entry.get("id") or "")


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _is_assistant_message(record: dict) -> bool:
    """rollout message 记录中 assistant 角色判定（兼容嵌套 message 字段）。"""
    stack = [record]
    while stack:
        node = stack.pop()
        if isinstance(node, dict):
            if node.get("role") == "assistant":
                return True
            stack.extend(node.values())
        elif isinstance(node, list):
            stack.extend(node)
    return False


def _roles_and_content(request: dict) -> list[tuple[str, str]]:
    """按顺序返回请求 messages 的 (role, 文本)；只用于历史断言，不修改请求。"""
    out = []
    for message in request.get("messages") or []:
        content = message.get("content")
        if isinstance(content, list):
            content = "".join(
                part.get("text", "") for part in content if isinstance(part, dict)
            )
        out.append((str(message.get("role") or ""), str(content or "")))
    return out


def _last_user_turn_text(request: dict) -> str:
    """本次请求对应的用户输入文本。

    引擎会在真实用户输入之后追加独立的 `user` 角色系统提醒块（`<system-reminder>`）；
    路由必须忽略这些块，否则后续回合会被误判成旧回合。
    """
    for role, content in reversed(_roles_and_content(request)):
        if role == "user" and not content.lstrip().startswith("<system-reminder>"):
            return content
    return ""


# ── 1) session_lifecycle_full ────────────────────────────────────────────────

def _run_session_lifecycle_full(cx: lib.DesktopCtx) -> None:
    env = cx.env()
    app = cx.session(env)
    sid1 = app.session_id
    assert sid1 is not None

    # 先创建一个空壳会话（只 create 不发消息），验证列表壳过滤。
    empty_sid = str(app.invoke("zhuye_create_session"))
    t1 = app.turn("请记住暗号：麒麟-2026。", timeout=cx.timeout())
    cx.checks.add("首会话回合正常结束", t1.succeeded, f"status={t1.status}")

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
    """时序全部由网关闸门驱动：A 挂起 → 切 B 并完成 → 热切模型组核对真实请求 → 放行 A → 切回 A。"""
    def router(request: dict, _req_no: int):
        # 只按本次请求的“最后一条用户输入”路由：会话历史里也含旧标记，若按全文匹配会把
        # 后续回合误判成挂起回合（这正是旧版用 sleep 猜时序时被掩盖的错配）。
        last_user = _last_user_turn_text(request)
        if "SESSION_A_SLOW" in last_user:
            # 纯挂起：请求已到达网关但响应被闸门扣住，直到测试显式放行。
            return [{"type": "hang", "reply": _text("A_RELEASED_TAIL")}]
        if "SESSION_B_PING" in last_user:
            return [_text("会话 B 已独立回复。")]
        if "SESSION_A_AFTER_PROMOTE" in last_user:
            return [_text("BG_PROMOTE_REPLY")]
        return [_text("ok")]

    alt_gw = None
    if cx.gateway:
        from desktop_gateway import DesktopScriptedGateway

        alt_gw = DesktopScriptedGateway(
            dialect="openai",
            script=[_text("会话 A 已切换到备用模型组。")],
            strict=True,
            expected_requests=1,
        )
    env = cx.env(
        router_override=router if cx.gateway else None,
        # 主网关：A 挂起回合、B 独立回合、A promote 回合各 1 次；热切后的回合走备用网关。
        gateway_expected_requests=3 if cx.gateway else None,
        extra_groups=(
            [{"id": "alt", "endpoint": "openai", "api_key": "", "base_url": alt_gw.base_url,
              "model": "alt-model-2"}] if cx.gateway else None
        ),
        extra_gateways=[alt_gw] if cx.gateway else None,
    )
    app = cx.session(env)
    sid_a = app.session_id
    assert sid_a is not None

    # 1) A 发起会被网关挂起的回合；等到网关确实进入挂起态，再切到 B。
    if cx.gateway:
        env.gateway.arm_hang()
    sub_a = app.prepare_and_submit("SESSION_A_SLOW: 请慢慢回答。", "sub-a", target_session_id=sid_a)
    assert sub_a.get("boundSessionId") == sid_a
    if cx.gateway:
        assert env.gateway.wait_until_hanging(cx.timeout()), "网关未进入挂起态"
        # 请求已到达网关且轮次已启动，但闸门扣住响应：此时不得出现终态。
        a_types = [lib.etype(e) for e in app.scoped_events(sid_a)]
        cx.checks.add(
            "会话 A 的请求已到达网关并挂起，轮次已启动且无终态",
            "turn_started" in a_types and not any(t in lib.TURN_TERMINAL for t in a_types)
            and len(env.gateway.requests) == 1,
            f"types={a_types[-4:]}, reqs={len(env.gateway.requests)}",
        )

    sid_b = str(app.invoke("zhuye_create_session"))
    bind_b = app.invoke("zhuye_bind_session", {"id": sid_b})
    cx.checks.add(
        "运行中从会话 A 切到会话 B（zhuye_bind_session 成功不取消 A）",
        isinstance(bind_b, dict) and "permission_mode" in bind_b,
        f"bind_b={bind_b}",
    )

    # 2) 在会话 B 发一轮独立对话（不中断后台 A）——经 prepare_and_submit 走普通用户路径。
    tb_sub = app.prepare_and_submit("SESSION_B_PING: 你好，这是会话 B。", "sub-b", target_session_id=sid_b)
    assert tb_sub.get("boundSessionId") == sid_b
    tb = app.wait_turn_end("sub-b", timeout=cx.timeout())
    cx.checks.add("切走后新会话 B 独立回合正常完成", tb.succeeded, f"status={tb.status}")

    # 3) A 仍挂起时热切模型组；前台（当前绑定 B）发一轮请求，核对该请求实际命中目标模型组。
    if cx.gateway:
        app.switch_active_group("alt")
        hot_sub = app.prepare_and_submit("SESSION_B_HOTSWITCH: 热切后请回复。", "sub-hot", target_session_id=sid_b)
        assert hot_sub.get("boundSessionId") == sid_b
        t_hot = app.wait_turn_end("sub-hot", timeout=cx.timeout())
        # 主网关此刻应恰好收到 A（挂起）与 B 两个请求；热切后的前台请求只去备用网关。
        main_reqs_before_switch = 2
        cx.checks.add(
            "zhuye_switch_active_group 热切后前台新请求实际命中目标模型组",
            t_hot.succeeded and len(alt_gw.requests) == 1
            and alt_gw.requests[-1].get("model") == "alt-model-2"
            and "备用模型组" in t_hot.final_text
            and len(env.gateway.requests) == main_reqs_before_switch,
            f"alt_reqs={len(alt_gw.requests)}, main_reqs={len(env.gateway.requests)}, text={t_hot.final_text!r}",
        )
        a_still = [lib.etype(e) for e in app.scoped_events(sid_a)]
        cx.checks.add(
            "热切模型组不会取消后台挂起的会话 A",
            not any(t in lib.TURN_TERMINAL for t in a_still),
            f"types={a_still[-3:]}",
        )
        # 切回主组，保证放行后 A 的收尾与后续回合走原配置。
        app.switch_active_group("e2e")

    # 4) 等待后台 A 在 zhuye_session_event 上推送终态（先放行闸门）。
    if cx.gateway:
        env.gateway.release()
    bg_complete = app.wait_background(
        lambda p: p.get("session_id") == sid_a
        and (p.get("event") or {}).get("msg", {}).get("type") in lib.TURN_TERMINAL,
        timeout=cx.timeout(),
        what="后台会话 A 终态",
    )
    bg_type = (bg_complete.get("event") or {}).get("msg", {}).get("type")
    bg_turn = (bg_complete.get("event") or {}).get("msg", {}).get("turn_id")
    ta = app.wait_turn_end("sub-a", timeout=cx.timeout())
    cx.checks.add(
        "后台会话 A 持续运行并经 zhuye_session_event 推送同一轮次终态",
        bg_type == "turn_complete" and ta.succeeded and bg_turn == ta.turn_id
        and "A_RELEASED_TAIL" in ta.text and "备用模型组" not in ta.text,
        f"bg_event={bg_type}, bg_turn={bg_turn}, turn={ta.turn_id}, text={ta.text!r}",
    )

    # 5) 切回会话 A（promote 复用同一线程与 forwarder），验证不双发 delta。
    app.invoke("zhuye_bind_session", {"id": sid_a})
    pm_sub = app.prepare_and_submit("SESSION_A_AFTER_PROMOTE: 请只回复 BG_PROMOTE_REPLY。", "sub-pm",
                                    target_session_id=sid_a)
    assert pm_sub.get("boundSessionId") == sid_a
    t_promote = app.wait_turn_end("sub-pm", timeout=cx.timeout())
    delta_count = sum(
        1
        for e in t_promote.events
        if lib.etype(e) in ("agent_message_delta", "agent_message")
    )
    exact_once = (
        t_promote.final_text.count("BG_PROMOTE_REPLY") == 1
        if cx.gateway
        else (t_promote.succeeded and delta_count >= 1)
    )
    cx.checks.add(
        "切回会话 A promote 后无事件双发且正常完成",
        t_promote.succeeded and exact_once,
        f"final={t_promote.final_text!r}, events={delta_count}",
    )


BACKGROUND_SESSION_SWITCH = lib.Scenario(
    "background_session_switch",
    "桌面独有：运行中会话 demote 后台持续运行（zhuye_session_event）→ 热切模型组 → 切回 promote 不双发",
    _run_background_session_switch,
    effort="low",
)


# ── 3) cross_process_restart ─────────────────────────────────────────────────

def _run_cross_process_restart(cx: lib.DesktopCtx) -> None:
    """随机标识只放在首轮用户输入；固定回复不复述。恢复与否由第二进程的真实请求和新增记录判定。"""
    token = "RESTART-" + secrets.token_hex(6)
    marker = "SECOND-" + secrets.token_hex(4)

    def router(request: dict, _req_no: int):
        # 固定回复永远不复述标识；恢复与否完全由请求内容与新增记录判定。
        return [_text("固定回复：已收到你的消息。")]

    # 首轮 + 第二轮 + 空白会话负对照各 1 次模型请求。
    env = cx.env(router_override=router if cx.gateway else None,
                 gateway_expected_requests=3 if cx.gateway else None)

    # 进程 1：建会话、以随机标识发首轮，并记录首轮结束时的 rollout 记录边界。
    app1 = cx.session(env, label="proc1")
    sid = app1.session_id
    assert sid is not None
    t1 = app1.prepare_and_submit(f"第一轮：请牢记跨进程标识「{token}」。", "restart-1", target_session_id=sid)
    assert t1.get("boundSessionId") == sid
    turn1 = app1.wait_turn_end("restart-1", timeout=cx.timeout())
    cx.checks.add("进程 1 会话首轮成功落盘", turn1.succeeded, f"status={turn1.status}")
    cx.checks.add(
        "固定回复不复述首轮随机标识",
        token not in turn1.final_text and token not in turn1.text,
        f"text={turn1.text!r}",
    )
    # 首轮进程关闭后再取记录边界：关闭会刷新收尾记录（如 input_disposition），边界必须以落盘终态为准。
    app1.close()
    records_before = env.rollout_records(sid)
    files_before = env.rollout_files(sid)
    cx.checks.add(
        "进程 1 关闭后首轮历史已落盘且随机标识只在用户历史记录中",
        len(records_before) >= 2
        and token in json.dumps(records_before, ensure_ascii=False)
        and all(token not in json.dumps(r, ensure_ascii=False)
                for r in records_before if r.get("type") == "message"
                and _is_assistant_message(r)),
        f"records={len(records_before)}, files={len(files_before)}",
    )

    # 进程 2：同隔离 HOME 启动全新 bridge，绑定历史 sid，以**不含标识**的新问题发起请求。
    app2 = cx.session(env, resume=sid, label="proc2")
    assert app2.session_id == sid
    turn2 = app2.turn(f"第二轮：刚才的标识是什么？另外请忽略 {marker} 这串无关字符。",
                      sub_id="restart-2", timeout=cx.timeout())
    records_after = env.rollout_records(sid)
    files_after = env.rollout_files(sid)

    # 判据 1：第二进程实际发出的模型请求里，标识仅在历史 user 消息出现一次，新输入出现一次。
    request_ok = False
    detail_req = "非网关轨不核对请求"
    if cx.gateway:
        second_requests = [
            r for r in env.gateway.requests
            if marker in json.dumps(r.get("messages") or [], ensure_ascii=False)
        ]
        if len(second_requests) == 1:
            roles = _roles_and_content(second_requests[0])
            token_idx = [i for i, (_, content) in enumerate(roles) if token in content]
            marker_idx = [i for i, (_, content) in enumerate(roles) if marker in content]
            # 标识只在历史 user 消息出现一次；新输入只出现一次且位于历史之后；assistant 回复不含标识。
            request_ok = (
                token_idx == [i for i, (role, _) in enumerate(roles) if role == "user" and token in roles[i][1]]
                and len(token_idx) == 1 and roles[token_idx[0]][0] == "user"
                and len(marker_idx) == 1 and roles[marker_idx[0]][0] == "user"
                and token_idx[0] < marker_idx[0]
                and all(token not in content for role, content in roles if role == "assistant")
            )
            detail_req = (f"token_idx={token_idx} marker_idx={marker_idx} "
                          f"roles={[role for role, _ in roles]}")
        else:
            detail_req = f"含新输入的请求数={len(second_requests)}"

    # 判据 2：新增记录必须绑定第二轮的新 turn_id 并含新输入；首轮记录仍绑定首轮 turn_id。
    # 不按前缀整体相等比较（进程间 prompt_snapshot 等会话级记录可合法变化），按 turn_id 归属判定。
    def _turn_id_of(record: dict):
        stack = [record]
        while stack:
            node = stack.pop()
            if isinstance(node, dict):
                if node.get("turn_id"):
                    return node["turn_id"]
                stack.extend(node.values())
        return None

    # 新增记录 = 以首轮结束时的记录数为边界的尾部；首轮记录（含首轮 turn_id）必须原样保留。
    new_records = records_after[len(records_before):]
    kept_records = records_after[:len(records_before)]
    t2_records = [r for r in new_records if _turn_id_of(r) == turn2.turn_id]
    increment_ok = (
        len(records_before) >= 2 and len(new_records) >= 2
        and [r.get("type") for r in kept_records] == [r.get("type") for r in records_before]
        and {_turn_id_of(r) for r in kept_records if _turn_id_of(r)} == {turn1.turn_id}
        and len(t2_records) >= 2
        # 新增记录中凡带轮次归属者，必须全部绑定第二轮新 turn_id；不得出现首轮 turn_id。
        and {_turn_id_of(r) for r in new_records if _turn_id_of(r)} == {turn2.turn_id}
        and marker in json.dumps(t2_records, ensure_ascii=False)
        and turn2.turn_id != turn1.turn_id
    )
    increment_detail = (
        f"before={len(records_before)} after={len(records_after)} new={len(new_records)} "
        f"kept_ids={sorted({_turn_id_of(r) for r in kept_records if _turn_id_of(r)})} "
        f"new_ids={sorted({_turn_id_of(r) for r in new_records if _turn_id_of(r)})} "
        f"t1={turn1.turn_id} t2={turn2.turn_id} t2_recs={len(t2_records)}"
    )
    cx.checks.add(
        "进程 2 重启后新请求携带正确历史且新增 rollout 记录绑定新轮次",
        turn2.succeeded and request_ok and increment_ok,
        f"{detail_req}; {increment_detail}; files {len(files_before)}->{len(files_after)}",
    )

    # 负对照：另起空白会话，同样提问，模型请求中不得出现标识（历史不得串会话）。
    blank_sid = str(app2.invoke("zhuye_create_session"))
    app2.invoke("zhuye_bind_session", {"id": blank_sid})
    blank_marker = "BLANK-" + secrets.token_hex(4)
    blank_sub = app2.prepare_and_submit(f"空白会话：刚才的标识是什么？参考 {blank_marker}", "blank-1",
                                        target_session_id=blank_sid)
    assert blank_sub.get("boundSessionId") == blank_sid
    app2.wait_turn_end("blank-1", timeout=cx.timeout())
    blank_ok = True
    detail_blank = "非网关轨不核对请求"
    if cx.gateway:
        blank_requests = [
            r for r in env.gateway.requests
            if blank_marker in json.dumps(r.get("messages") or [], ensure_ascii=False)
        ]
        blank_ok = len(blank_requests) == 1 and token not in json.dumps(
            blank_requests[0].get("messages") or [], ensure_ascii=False
        )
        detail_blank = f"blank_requests={len(blank_requests)}"
    cx.checks.add("空白会话负对照：历史不串会话", blank_ok, detail_blank)


CROSS_PROCESS_RESTART = lib.Scenario(
    "cross_process_restart",
    "桌面独有：跨 desktop_ipc_bridge 进程重启后以新请求与新增记录举证历史恢复",
    _run_cross_process_restart,
    effort="low",
)
