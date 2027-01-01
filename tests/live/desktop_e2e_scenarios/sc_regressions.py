"""regressions 组场景：在途热切换、小窗口收口、计划审批闭环与断流终态。

这些场景断言宿主事件、落盘记录和请求体，不依赖界面：
- `inflight_hot_switch`: 回合进行中切换模型 / 模型组 / 思考强度 / 权限模式，在途回合不被取消；
- `compact_after_smaller_window`: 大上下文会话切到更小窗口后，下一回合压缩或明确收口；
- `plan_idle_unmatched_isolation`: 空闲批准后开始执行、未命中审批必须报错、同工作区两会话不串计划；
- `turn_stream_closed_abort`: 回合流在没有终态时关闭，宿主补发中止终态。
"""

from __future__ import annotations

import json
import os
import time

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _echo() -> dict:
    return {"type": "request_echo"}


def _aborted(events: list[dict]) -> list[dict]:
    return [lib._msg(e) for e in events if lib.etype(e) == "turn_aborted"]


def _gw_requests(env: lib.DesktopEnv) -> list[dict]:
    gw = env.gateway
    return list(getattr(gw, "requests", []) or [])


# ── 1) inflight_hot_switch ───────────────────────────────────────────────────


def _run_inflight_hot_switch(cx: lib.DesktopCtx) -> None:
    env = cx.env(
        extra_groups=[
            {
                "id": "alt",
                "endpoint": "openai",
                "api_key": "",
                "model": "alt-hot-2",
            }
        ],
        script_override=[
            {
                "type": "hang",
                "prefix": {"type": "text", "text": "INFLIGHT_PREFIX_"},
                "reply": {"type": "text", "text": "INFLIGHT_DONE"},
                "hang_timeout": 45,
            },
            _echo(),
        ],
        model_windows={"gateway-1": 128000, "alt-hot-1": 128000, "alt-hot-2": 128000},
    )
    app = cx.session(env)
    gw = env.gateway
    assert gw is not None
    gw.arm_hang()

    app.submit_user_input(
        "INFLIGHT_TURN: 请持续输出，不要提前结束。",
        thread_settings={"approval_policy": "full_access"},
    )
    app.wait(lambda e: lib.etype(e) == "turn_started", cx.timeout(), what="inflight turn_started")
    hanging = gw.wait_until_hanging(timeout=20.0)
    cx.checks.add("在途回合已进入挂起流，便于中途热切换", hanging, f"hanging={hanging}")

    switch_errors: list[str] = []
    try:
        app.invoke("zhuye_set_model", {"group": "e2e", "model": "gateway-hot-b"})
    except lib.IpcError as exc:
        switch_errors.append(f"set_model:{exc}")
    try:
        app.switch_active_group("alt")
    except lib.IpcError as exc:
        switch_errors.append(f"switch_group:{exc}")
    try:
        app.set_effort("low")
    except lib.IpcError as exc:
        switch_errors.append(f"set_effort:{exc}")
    try:
        app.set_permission_mode("prompt")
    except lib.IpcError as exc:
        switch_errors.append(f"set_permission:{exc}")

    aborted_during = _aborted(app.events)
    cx.checks.add(
        "在途回合中切换模型/组/强度/权限均成功且未取消回合",
        hanging and not switch_errors and not aborted_during,
        f"errors={switch_errors}, aborted={aborted_during}, status={not aborted_during}",
    )

    gw.release()
    terminal = app.wait(
        lambda e: lib.etype(e) in lib.TURN_TERMINAL,
        cx.timeout(),
        what="在途回合终态",
    )
    cx.checks.add(
        "放行后在途回合以成功终态收口",
        lib.etype(terminal) == "turn_complete",
        f"terminal={lib.etype(terminal)}, reason={lib._msg(terminal).get('reason')}",
    )

    t_next = app.turn("NEXT_AFTER_SWITCH: 回报当前请求模型。", timeout=cx.timeout())
    next_req = _gw_requests(env)[-1] if _gw_requests(env) else {}
    next_model = str(next_req.get("model") or "")
    status = app.invoke("zhuye_agent_status") or {}
    effort = str(app.invoke("zhuye_get_effort") or "")
    cx.checks.add(
        "热切换后的下一轮请求落到新模型组，且思考强度已更新",
        t_next.completed
        and ("alt-hot" in next_model or "alt-hot" in str(status.get("model") or ""))
        and "low" in effort.lower(),
        f"next_model={next_model!r}, status_model={status.get('model')!r}, effort={effort!r}",
    )


INFLIGHT_HOT_SWITCH = lib.Scenario(
    "inflight_hot_switch",
    "回合进行中切换模型、模型组、思考强度和权限模式，在途回合不被取消",
    _run_inflight_hot_switch,
    effort="high",
    gateway_only=True,
)


# ── 2) compact_after_smaller_window ──────────────────────────────────────────


def _request_message_tokens(request: dict) -> int:
    """按网关同一口径估算请求里的对话 token，不含工具 schema。"""
    import desktop_gateway_validate as validate

    total = 0
    for msg in request.get("messages") or []:
        total += validate.estimate_tokens(lib._wire_content_text(msg.get("content")))
    return total


def _run_compact_after_smaller_window(cx: lib.DesktopCtx) -> None:
    wide = 32000
    narrow = 4500
    # 大块放在较早回合，随后用短回合把它们推出 keep_recent=40，压缩时才裁得动。
    bulky_rounds = 12
    recent_rounds = 24
    bulky = "大窗口旧上下文。" * 80
    recent = "近讯。" * 4

    def router(request: dict, req_no: int) -> list[dict]:
        blob = json.dumps(request, ensure_ascii=False)
        if "你是一个专业的对话摘要助手" in blob:
            return [_text("<summary>\n摘要：保留 LARGE_CTX_PIN。\n</summary>")]
        if "AFTER_SHRINK_PROBE" in blob or "AFTER_SHRINK_FOLLOWUP" in blob:
            # 探测回合只回短文本。整段 request_echo 会立刻把刚压下去的窗口重新填满。
            return [_text("窄窗口回合已继续。")]
        # 每轮回复带序号，避免连续相同输出触发 session_poisoned 丢掉历史。
        return [_text(f"已记录第 {req_no} 轮。")]

    env = cx.env(
        window=wide,
        model_windows={"gateway-1": wide, "gateway-narrow": narrow},
        router_override=router,
    )
    app = cx.session(env)

    t0 = app.turn("LARGE_CTX_PIN: 请记住这个标记。", timeout=cx.timeout())
    last_ok = t0.completed
    for idx in range(bulky_rounds):
        turn = app.turn(f"LARGE_CTX_BULK_{idx}: {bulky}", timeout=cx.timeout())
        last_ok = last_ok and turn.completed
    for idx in range(recent_rounds):
        turn = app.turn(f"LARGE_CTX_ROUND_{idx}: {recent}", timeout=cx.timeout())
        last_ok = last_ok and turn.completed
    wide_req = _gw_requests(env)[-1] if _gw_requests(env) else {}
    wide_tokens = _request_message_tokens(wide_req)
    cx.checks.add(
        "大窗口会话的对话规模已超过即将切换的窄窗口",
        t0.completed and last_ok and wide_tokens > narrow and "LARGE_CTX_BULK_0" in json.dumps(wide_req, ensure_ascii=False),
        f"first={t0.status}, tokens={wide_tokens}, narrow={narrow}",
    )

    app.invoke("zhuye_set_model", {"group": "e2e", "model": "gateway-narrow"})
    # 切模后再启用窄窗口硬校验，避免积累阶段的合法大请求被 400。
    if env.gateway is not None:
        env.gateway.context_window = narrow
    before = len(_gw_requests(env))
    events_before = len(app.events)
    t_next = None
    next_error = ""
    try:
        t_next = app.turn(
            "AFTER_SHRINK_PROBE: 继续，不要让用户手工接管。",
            timeout=cx.timeout(),
        )
    except (lib.WaitTimeout, lib.IpcError) as exc:
        next_error = str(exc)

    # 只认切换后新增的压缩或收口，避免把更早回合的事件算进来。
    events = list(app.events)[events_before:] + list(getattr(app, "bg_events", []) or [])
    if t_next is not None:
        events.extend(t_next.events)
    compacted = any(
        lib.etype(e) == "context_compacted" and (lib._msg(e).get("strategy") != "noop")
        for e in events
    )
    codes = []
    if t_next is not None:
        codes = list(t_next.error_codes)
        if t_next.aborted_reason:
            codes.append(str((t_next.aborted_reason or {}).get("code") or ""))
    explicit_close = any(
        str(code).lower()
        in (
            "compact_unavailable_window_full",
            "compact_rapid_refill_window_full",
            "context_window_exceeded",
        )
        for code in codes
    )
    completed_ok = bool(t_next and t_next.completed)
    next_reqs = _gw_requests(env)[before:]
    next_req = next_reqs[-1] if next_reqs else {}
    next_blob = json.dumps(next_req, ensure_ascii=False)
    next_tokens = _request_message_tokens(next_req)
    history_kept = "LARGE_CTX_PIN" in next_blob or "摘要" in next_blob
    fitted = bool(next_req) and next_tokens <= narrow
    violations = list(getattr(env.gateway, "violations", []) or [])
    # 下一回合必须先压缩并把请求收进窄窗口，或给出明确超窗收口。
    closed_cleanly = (completed_ok and compacted and history_kept and fitted) or explicit_close
    cx.checks.add(
        "切到更小窗口后下一回合压缩或明确收口，而不是连续超窗失败",
        closed_cleanly and not next_error and not violations and "INVALID_REQUEST" not in codes,
        f"compacted={compacted}, completed={completed_ok}, codes={codes}, "
        f"error={next_error!r}, violations={violations}, reqs={len(next_reqs)}, "
        f"next_tokens={next_tokens}, history_kept={history_kept}",
    )

    if completed_ok:
        t_follow = app.turn("AFTER_SHRINK_FOLLOWUP: 再确认会话仍可继续。", timeout=cx.timeout())
        follow_reqs = _gw_requests(env)[before + len(next_reqs):]
        follow_blob = json.dumps(follow_reqs[-1], ensure_ascii=False) if follow_reqs else ""
        cx.checks.add(
            "小窗口收口后无需人工接管即可继续对话",
            t_follow.completed and bool(follow_reqs) and "AFTER_SHRINK_FOLLOWUP" in follow_blob,
            f"status={t_follow.status}, follow_reqs={len(follow_reqs)}",
        )
    else:
        status = app.invoke("zhuye_agent_status")
        cx.checks.add(
            "小窗口明确收口后宿主仍可查询，无需人工接管进程",
            isinstance(status, dict),
            f"status={status}",
        )


COMPACT_AFTER_SMALLER_WINDOW = lib.Scenario(
    "compact_after_smaller_window",
    "大上下文会话切到更小窗口模型后，下一回合先压缩或明确收口",
    _run_compact_after_smaller_window,
    effort="low",
    gateway_only=True,
)


# ── 3) plan_idle_unmatched_isolation ─────────────────────────────────────────


def _plan_files(ws: str, sid: str) -> list[str]:
    root = os.path.join(ws, ".zhuye", "plan", "sessions", sid)
    if not os.path.isdir(root):
        return []
    return sorted(name for name in os.listdir(root) if name.endswith(".md"))


def _run_plan_idle_unmatched_isolation(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        msgs = request.get("messages") or []
        has_tool = any(m.get("role") == "tool" for m in msgs)
        if "PLAN_SESSION_B" in blob:
            return [_text("会话 B 没有计划。")]
        # 空闲批准后宿主会派发「Plan approved」实施回合，这时才允许写产物。
        # 规划阶段的 PlanWrite 也会留下 tool 消息，不能把计划正文里的文件名当成已经写完。
        if "Plan approved" in blob:
            wrote = any(
                isinstance(call, dict) and call.get("name") == "write"
                for m in msgs
                for call in (m.get("tool_calls") or [])
            )
            if wrote:
                return [_text("计划已执行完毕。")]
            return [_tool("write", {"path": "idle-plan.txt", "content": "executed\n"})]
        if "PLAN_IDLE" in blob:
            if has_tool:
                return [_text("草稿已写好，等待空闲提交。")]
            return [
                _tool(
                    "PlanWrite",
                    {
                        "path": "draft.md",
                        "content": "# 空闲批准计划\n\n- 创建 idle-plan.txt",
                    },
                )
            ]
        return [_text("ok")]

    env = cx.env(router_override=router)
    app = cx.session(env)
    sid_a = app.session_id
    assert sid_a is not None
    app.set_permission_mode("plan")

    t_plan = app.turn("PLAN_IDLE: 请先写下创建 idle-plan.txt 的计划草稿，不要提交审批。", timeout=cx.timeout())
    # 规划回合结束后进程空闲，再由 ExitPlanMode 拉起审批门。
    app.invoke("zhuye_exit_plan_mode")
    plan_evt = app.wait(
        lambda e: lib.etype(e) == "plan_ready",
        cx.timeout(),
        what="plan_ready",
        auto_approve=False,
    )
    plan_id = str(lib._msg(plan_evt).get("plan_id") or "")
    idle_files = _plan_files(env.ws, sid_a)
    cx.checks.add(
        "空闲提交后计划落在会话专属目录且审批仍挂起",
        t_plan.completed and bool(plan_id) and bool(idle_files),
        f"plan_id={plan_id!r}, files={idle_files}, status={t_plan.status}",
    )

    unmatched = app.invoke_err(
        "zhuye_plan_approval",
        {"id": "00000000-0000-4000-8000-000000000099", "choice": "auto_mode"},
    )
    unmatched_msg = str(
        unmatched.get("msg") if isinstance(unmatched, dict) else unmatched
    )
    # 同会话重绑是短路，用来读取当前线程上的未决审批，确认未命中回执没有取消原计划。
    pending_after_miss = (app.invoke("zhuye_bind_session", {"id": sid_a}) or {}).get("pending_gates") or []
    still_pending = any(
        str((gate.get("kind") or {}).get("plan_id") or gate.get("request_id") or "") == plan_id
        for gate in pending_after_miss
        if isinstance(gate, dict)
    )
    cx.checks.add(
        "未命中的计划审批必须报错，不能静默丢弃",
        bool(unmatched_msg.strip()) and still_pending and not cx.exists(env.ws, "idle-plan.txt"),
        f"error={unmatched_msg!r}, pending={pending_after_miss}",
    )

    # 同一工作区的第二个会话不得看到会话 A 的计划。
    sid_b = str(app.invoke("zhuye_create_session"))
    bind_b = app.invoke("zhuye_bind_session", {"id": sid_b}) or {}
    pending_b = bind_b.get("pending_gates") or []
    files_b = _plan_files(env.ws, sid_b)
    t_b = app.turn("PLAN_SESSION_B: 当前会话有没有待批准计划？", timeout=cx.timeout())
    cx.checks.add(
        "同一工作区的两个会话不串用计划",
        t_b.completed and not pending_b and not files_b,
        f"pending_b={pending_b}, files_b={files_b}, files_a={idle_files}",
    )

    bind_a = app.invoke("zhuye_bind_session", {"id": sid_a}) or {}
    pending_a = bind_a.get("pending_gates") or []
    cx.checks.add(
        "切回会话 A 后仍能看到未决计划审批",
        bool(pending_a),
        f"pending_a={pending_a}",
    )
    approve_ok, approve_payload = app.invoke_raw(
        "zhuye_plan_approval",
        {"id": plan_id, "choice": "auto_mode"},
    )
    # 空闲批准应启动执行回合；等待写出产物或后续终态。
    deadline = time.monotonic() + cx.timeout()
    started_exec = False
    while time.monotonic() < deadline:
        if cx.exists(env.ws, "idle-plan.txt"):
            started_exec = True
            break
        if any(lib.etype(e) == "plan_approved" for e in app.events):
            started_exec = True
            if cx.exists(env.ws, "idle-plan.txt"):
                break
        time.sleep(0.2)
    # 执行回合可能仍在跑，给一次收口等待。
    try:
        app.wait(
            lambda e: lib.etype(e) in lib.TURN_TERMINAL,
            20.0,
            what="空闲批准后的执行终态",
        )
    except lib.WaitTimeout:
        pass
    executed = cx.exists(env.ws, "idle-plan.txt")
    cx.checks.add(
        "空闲时批准计划后开始执行",
        approve_ok and executed,
        f"approve_ok={approve_ok}, payload={approve_payload!r}, "
        f"exists={executed}, started={started_exec}, status={executed}",
    )


PLAN_IDLE_UNMATCHED_ISOLATION = lib.Scenario(
    "plan_idle_unmatched_isolation",
    "空闲批准计划后执行；未命中审批报错；同工作区两会话不串计划",
    _run_plan_idle_unmatched_isolation,
    effort="low",
    gateway_only=True,
)


# ── 4) turn_stream_closed_abort ──────────────────────────────────────────────


def _run_turn_stream_closed_abort(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request, ensure_ascii=False)
        # 探测回合及其重试一律半截断流，避免引擎重连后把断流伪装成成功。
        if "STREAM_CLOSE_PROBE" in blob:
            return [{"type": "disconnect", "phase": "text", "text": "STREAM_OPEN_PARTIAL"}]
        return [_text("断流后可以继续对话。")]

    env = cx.env(router_override=router)
    app = cx.session(env)

    app.submit_user_input("STREAM_CLOSE_PROBE: 请开始输出。")
    started = app.wait(
        lambda e: lib.etype(e) == "turn_started",
        cx.timeout(),
        what="turn_started",
    )
    turn_id = lib._msg(started).get("turn_id")
    cx.checks.add("回合流已打开", bool(turn_id), f"turn_id={turn_id}")

    terminal = None
    try:
        terminal = app.wait(
            lambda e: lib.etype(e) in lib.TURN_TERMINAL
            or (
                lib.etype(e) == "error"
                and str(lib._msg(e).get("code") or "") == "turn_stream_closed"
            ),
            120.0,
            what="断流后的中止终态",
            auto_approve=False,
        )
    except lib.WaitTimeout as exc:
        cx.checks.add("回合流关闭后宿主补发中止终态", False, str(exc))
        return

    aborted = lib.etype(terminal) == "turn_aborted"
    reason = lib._msg(terminal).get("reason") or {}
    code = ""
    if isinstance(reason, dict):
        err = reason.get("error") if isinstance(reason.get("error"), dict) else reason
        code = str((err or {}).get("code") or reason.get("code") or "")
    if not code and lib.etype(terminal) == "error":
        code = str(lib._msg(terminal).get("code") or "")
    cx.checks.add(
        "回合流在没有成功终态时关闭后出现中止终态",
        aborted and lib.etype(terminal) != "turn_complete",
        f"terminal={lib.etype(terminal)}, reason={reason}, code={code}",
    )

    status = None
    follow_detail = ""
    try:
        status = app.invoke("zhuye_agent_status")
        follow_detail = json.dumps(status, ensure_ascii=False)[:200]
    except (lib.IpcError, lib.BridgeDied) as exc:
        follow_detail = str(exc)
    cx.checks.add(
        "断流收口后宿主离开运行中，状态仍可查询",
        isinstance(status, dict),
        follow_detail,
    )


TURN_STREAM_CLOSED_ABORT = lib.Scenario(
    "turn_stream_closed_abort",
    "回合流在没有终态时关闭，宿主补发中止终态",
    _run_turn_stream_closed_abort,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [
    INFLIGHT_HOT_SWITCH,
    COMPACT_AFTER_SMALLER_WINDOW,
    PLAN_IDLE_UNMATCHED_ISOLATION,
    TURN_STREAM_CLOSED_ABORT,
]
