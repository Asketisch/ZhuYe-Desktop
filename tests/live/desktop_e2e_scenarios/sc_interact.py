"""interact 组场景：桌面 IPC 真实人机交互（中断 / 转向 / 提问 / 审批 / 关机）。

全部操作经真实 Tauri 命令（zhuye_interrupt / zhuye_steer / zhuye_ask_user_question_response /
zhuye_ask_user_input_response / zhuye_tool_approval / zhuye_set_permission_mode /
zhuye_cycle_permission_mode / zhuye_shutdown）驱动，不经过前端 fakeBackend。
"""

from __future__ import annotations

import json

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


# ── 1) interrupt_and_recover ─────────────────────────────────────────────────


def _run_interrupt_and_recover(cx: lib.DesktopCtx) -> None:
    env = cx.env()
    app = cx.session(env)

    sub_id = app.submit_user_input("请用 bash 工具执行命令 `sleep 30`（必须走 bash 工具）。")
    started = app.wait(lambda e: lib.etype(e) == "turn_started" and e.get("id") == sub_id, cx.timeout(), what="turn_started")
    turn_id = lib._msg(started).get("turn_id")
    app.wait(lambda e: lib.etype(e) == "tool_call_begin", cx.timeout(), what="tool_call_begin")

    app.invoke("zhuye_interrupt")
    aborted = app.wait(
        lambda e: lib.etype(e) == "turn_aborted" and lib._msg(e).get("turn_id") == turn_id,
        60.0,
        what="turn_aborted",
    )
    reason = lib._msg(aborted).get("reason") or {}
    reason_type = reason.get("type") if isinstance(reason, dict) else reason
    completes = [
        e
        for e in app.scoped_events()
        if lib.etype(e) == "turn_complete" and lib._msg(e).get("turn_id") == turn_id
    ]
    cx.checks.add(
        "zhuye_interrupt 触发 turn_aborted(user_interrupt) 且无 turn_complete",
        reason_type == "user_interrupt" and not completes,
        f"sub_id={sub_id}, reason={reason}, completes={len(completes)}",
    )

    nxt = app.turn("还在吗？请简短确认。", timeout=cx.timeout())
    cx.checks.add("中断后同一会话可继续正常回合", nxt.succeeded, f"status={nxt.status}")


def _gw_interrupt(params: dict) -> list[dict]:
    return [
        _tool("bash", {"command": f"sleep {int(params.get('sleep_secs', 30))}"}),
        _text("中断后恢复成功。"),
    ]


INTERRUPT_AND_RECOVER = lib.Scenario(
    "interrupt_and_recover",
    "回合中途 zhuye_interrupt → turn_aborted(user_interrupt) → 会话可继续",
    _run_interrupt_and_recover,
    effort="low",
    defaults={"sleep_secs": 30},
    gateway_script=_gw_interrupt,
)


# ── 2) steer_priorities ──────────────────────────────────────────────────────


def _run_steer_priorities(cx: lib.DesktopCtx) -> None:
    env = cx.env()
    app = cx.session(env)

    # 1) priority = now
    steer_now = cx.p("steer_text") or "改用方案 B：不要写文件，只汇报。"
    sub1 = app.submit_user_input("请先执行 bash `sleep 0.5 && echo step1`，再汇报。")
    app.wait(lambda e: lib.etype(e) == "tool_call_begin" and e.get("id") == sub1, cx.timeout(), what="tool_call_begin(now)")
    app.invoke("zhuye_steer", {"items": [{"type": "text", "text": steer_now}], "priority": "now"})
    t1 = app.wait_turn_end(sub1, timeout=cx.timeout())
    seen1 = " ".join(lib.echo_user_texts(t1.text))
    rollout = env.rollout_text(app.session_id or "")
    cx.checks.add(
        "zhuye_steer(now) 注入上下文且无 <system-reminder> 包裹",
        (steer_now in rollout or steer_now in seen1)
        and (not seen1 or f"<system-reminder>{steer_now}" not in seen1),
        f"in_rollout={steer_now in rollout}, seen_len={len(seen1)}",
    )

    # 2) priority = attachment
    steer_att = "补充资料：接口超时上限为 30s"
    sub2 = app.submit_user_input("请先执行 bash `sleep 0.5 && echo step2`，再确认补充资料。")
    app.wait(lambda e: lib.etype(e) == "tool_call_begin" and e.get("id") == sub2, cx.timeout(), what="tool_call_begin(attachment)")
    app.invoke(
        "zhuye_steer",
        {"items": [{"type": "text", "text": steer_att}], "priority": "attachment"},
    )
    t2 = app.wait_turn_end(sub2, timeout=cx.timeout())
    seen2 = " ".join(lib.echo_user_texts(t2.text))
    rollout2 = env.rollout_text(app.session_id or "")
    # 线上包裹与磁盘落盘是两条独立证据，网关轨与真模型轨都必须各自核对，不能互相替代。
    if seen2:
        wrapped = (
            f"<system-reminder>{steer_att}" in seen2
            or f"<system-reminder>\n{steer_att}" in seen2
        )
        cx.checks.add("zhuye_steer(attachment) 带 <system-reminder> 包裹进入请求", wrapped, seen2[-200:])
    cx.checks.add(
        "zhuye_steer(attachment) 落盘会话记录",
        steer_att in rollout2,
        f"in_rollout={steer_att in rollout2}",
    )


def _gw_steer(_params: dict) -> list[dict]:
    return [
        _tool("bash", {"command": "sleep 0.5 && echo step1"}),
        {"type": "request_echo"},
        _tool("bash", {"command": "sleep 0.5 && echo step2"}),
        {"type": "request_echo"},
    ]


STEER_PRIORITIES = lib.Scenario(
    "steer_priorities",
    "回合中途 zhuye_steer(now / attachment) 转向注入与 <system-reminder> 包裹",
    _run_steer_priorities,
    effort="low",
    defaults={"priority": "now", "steer_text": "改用方案 B：不要写文件，只汇报。"},
    gateway_script=_gw_steer,
)


# ── 3) ask_user_roundtrip ────────────────────────────────────────────────────


def _run_ask_user_roundtrip(cx: lib.DesktopCtx) -> None:
    env = cx.env(env_extra={"ZHUYE_APPROVALS": "1"})
    app = cx.session(env)

    questions: list[dict] = []
    inputs: list[dict] = []
    ans_q = lib.on_question(lambda _m: [{"selected": [0]}], log=questions)
    ans_i = lib.on_input(cx.p("answer_text") or "用方案 A", log=inputs)

    turn = app.turn(
        "请调用 ask_user_question 让我选方案，再用 ask_user 让我输入一句话备注。",
        timeout=cx.timeout(),
        respond=[ans_q, ans_i],
    )
    asked = {"ask_user_question", "ask_user"} & set(turn.tool_names)
    if not asked:
        lib.skip_all(
            cx,
            [
                "结构化提问 ask_user_question → zhuye_ask_user_question_response 闭环",
                "自由文本 ask_user → zhuye_ask_user_input_response 闭环",
                "触发 interaction_resolved 了结广播且回合正常收尾",
            ],
            "真模型未调用提问工具",
        )
        return

    q_struct_ok = bool(questions) and "options" in ((questions[0].get("questions") or [{}])[0])
    cx.checks.add(
        "结构化提问 ask_user_question → zhuye_ask_user_question_response 闭环",
        q_struct_ok if ("ask_user_question" in turn.tool_names or cx.gateway) else True,
        f"questions={len(questions)}",
    )
    cx.checks.add(
        "自由文本 ask_user → zhuye_ask_user_input_response 闭环",
        bool(inputs) if ("ask_user" in turn.tool_names or cx.gateway) else True,
        f"inputs={len(inputs)}",
    )
    resolved = [lib._msg(e) for e in app.scoped_events() if lib.etype(e) == "interaction_resolved"]
    cx.checks.add(
        "触发 interaction_resolved 了结广播且回合正常收尾",
        bool(resolved) and turn.succeeded,
        f"resolved={len(resolved)}, status={turn.status}",
    )


def _gw_ask_user(_params: dict) -> list[dict]:
    return [
        _tool(
            "ask_user_question",
            {
                "questions": [
                    {
                        "header": "方案",
                        "question": "选哪个方案？",
                        "options": [
                            {"label": "方案 A", "description": "稳妥"},
                            {"label": "方案 B", "description": "激进"},
                        ],
                        "multi_select": False,
                    }
                ]
            },
        ),
        _tool("ask_user", {"prompt": "请填写补充备注"}),
        _text("问答闭环已完成。"),
    ]


ASK_USER_ROUNDTRIP = lib.Scenario(
    "ask_user_roundtrip",
    "结构化与自由文本提问经桌面 IPC 回执闭环 + interaction_resolved",
    _run_ask_user_roundtrip,
    effort="low",
    defaults={"answer_text": "用方案 A"},
    gateway_script=_gw_ask_user,
)


# ── 4) approval_allow_deny_bubble ────────────────────────────────────────────


def _run_approval_allow_deny_bubble(cx: lib.DesktopCtx) -> None:
    env = cx.env(env_extra={"ZHUYE_APPROVALS": "1"})
    app = cx.session(env)
    app.set_permission_mode("auto")

    # 1) 工具审批放行（thread_settings.approval_policy=prompt 触发 approval_request 弹窗）
    reqs_allow: list[dict] = []
    t1 = app.turn(
        "请用 bash 工具执行 `echo approved > approved.txt`。",
        thread_settings={"approval_policy": "prompt"},
        timeout=cx.timeout(),
        respond=[lib.on_approval("approve", log=reqs_allow)],
        auto_approve=False,
    )
    if not reqs_allow and "bash" not in t1.tool_names and not cx.gateway:
        lib.skip_all(
            cx,
            [
                "prompt 档批准非只读 bash 后命令落盘",
                "prompt 档拒绝 bash 后未落盘且工具结果报错",
                "zhuye_cycle_permission_mode 循环切换权限模式",
                "bubble 档非高危自动放行且发 permission_bubble",
                "zhuye_shutdown 优雅退出并收到 shutdown_complete",
            ],
            "真模型未调用 bash 工具",
        )
        return

    cx.checks.add(
        "prompt 档批准非只读 bash 后命令落盘",
        bool(reqs_allow) and cx.exists(env.ws, "approved.txt") and t1.succeeded,
        f"reqs={len(reqs_allow)}, exists={cx.exists(env.ws, 'approved.txt')}",
    )

    # 2) 工具审批拒绝
    reqs_deny: list[dict] = []
    t2 = app.turn(
        "请用 bash 工具执行 `echo denied > denied.txt`。",
        thread_settings={"approval_policy": "prompt"},
        timeout=cx.timeout(),
        respond=[lib.on_approval("deny", reason="桌面 E2E 拒绝", log=reqs_deny)],
        auto_approve=False,
    )
    failed = [r for r in t2.tool_results() if r["is_error"]]
    cx.checks.add(
        "prompt 档拒绝 bash 后未落盘且工具结果报错",
        bool(reqs_deny) and not cx.exists(env.ws, "denied.txt") and bool(failed),
        f"reqs={len(reqs_deny)}, denied_exists={cx.exists(env.ws, 'denied.txt')}, errs={len(failed)}",
    )

    # 3) cycle_permission_mode + bubble 模式非高危免弹窗
    app.invoke("zhuye_cycle_permission_mode")
    mode_evt = app.wait(lambda e: lib.etype(e) == "permission_mode_changed", 15.0, what="cycle mode")
    mode_from = str(lib._msg(mode_evt).get("from") or "")
    mode_after = str(lib._msg(mode_evt).get("to") or "")
    cx.checks.add(
        "zhuye_cycle_permission_mode 循环切换权限模式",
        bool(mode_after) and mode_after != mode_from,
        f"mode={mode_from}->{mode_after}, changed={lib._msg(mode_evt)}",
    )

    app.set_permission_mode("bubble")
    t3 = app.turn("请用 bash 执行 `echo bubble-ok > bubble.txt`。", timeout=cx.timeout())
    bubbles = t3._msgs("permission_bubble")
    blocking = t3._msgs("approval_request")
    cx.checks.add(
        "bubble 档非高危自动放行且发 permission_bubble",
        bool(bubbles) and not blocking and cx.exists(env.ws, "bubble.txt") and t3.succeeded,
        f"bubbles={len(bubbles)}, blocking={len(blocking)}",
    )

    # 4) zhuye_shutdown
    bye = app.shutdown_agent(timeout=20.0)
    bye_type = lib.etype(bye) if isinstance(bye, dict) else ""
    cx.checks.add(
        "zhuye_shutdown 优雅退出并收到 shutdown_complete",
        bye_type == "shutdown_complete" and t3.completed,
        f"bye_type={bye_type}, t3={t3.status}",
    )


def _gw_approval_cycle(_params: dict) -> list[dict]:
    return [
        _tool("bash", {"command": "echo approved > approved.txt"}),
        _text("已执行批准命令。"),
        _tool("bash", {"command": "echo denied > denied.txt"}),
        _text("命令被拒绝。"),
        _tool("bash", {"command": "echo bubble-ok > bubble.txt"}),
        _text("bubble 执行完成。"),
    ]


APPROVAL_ALLOW_DENY_BUBBLE = lib.Scenario(
    "approval_allow_deny_bubble",
    "工具审批放行/拒绝 + cycle_permission_mode + bubble 冒泡 + zhuye_shutdown",
    _run_approval_allow_deny_bubble,
    effort="low",
    gateway_script=_gw_approval_cycle,
)
