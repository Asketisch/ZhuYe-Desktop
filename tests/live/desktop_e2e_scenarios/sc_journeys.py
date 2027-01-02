"""journeys 组场景：按 P0 旅程补齐桌面端端到端证据（J01 / J02 / J05 / J07 / J09）。

每个场景都从「可判定的任务」出发：先构造会失败、会挂起或会分叉的初始状态，
再验证桌面宿主在真实桥接、真实服务与真实事件流下的最终产物与副作用边界。
请求内容级断言只在离线网关轨成立（脚本化模型可复现），真模型轨显式记为跳过。
"""

from __future__ import annotations

import json
import os
import secrets
import subprocess
import threading

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _blob(request: dict) -> str:
    return json.dumps(request.get("messages") or [], ensure_ascii=False)


def _tool_results_text(turn: lib.Turn) -> str:
    parts = []
    for item in turn.tool_results():
        out = item.get("output") or {}
        content = out.get("content")
        if isinstance(content, str):
            parts.append(content)
        elif isinstance(content, list):
            for block in content:
                if isinstance(block, dict) and block.get("type") == "text":
                    parts.append(str(block.get("text") or ""))
    return "\n".join(parts)


# ── J01 prepared_first_turn ────────────────────────────────────────────────


def _run_prepared_first_turn(cx: lib.DesktopCtx) -> None:
    """首轮走宿主预备提交入口：绑定、提交 ID 回执、首轮请求与第二轮历史顺序。"""
    marker = "J01-" + secrets.token_hex(4)

    def router(request: dict, _req_no: int) -> list[dict]:
        if marker in _blob(request):
            return [_text(f"已结合历史回复 {marker}。")]
        return [_text(f"已收到 {marker} 的首条消息。")]

    env = cx.env(
        router_override=router if cx.gateway else None,
        gateway_expected_requests=2 if cx.gateway else None,
    )
    app = cx.session(env, label="j01")

    reply = app.prepare_and_submit(f"首轮消息：{marker}", "j01-1")
    sid = str(reply.get("boundSessionId") or "")
    turn1 = app.wait_turn_end("j01-1", timeout=cx.timeout())
    cx.checks.add(
        "prepare_and_submit 回执绑定真实会话并回显提交 ID",
        bool(sid)
        and reply.get("submissionId") == "j01-1"
        and turn1.succeeded,
        f"reply={reply}, status={turn1.status}",
    )

    reply2 = app.prepare_and_submit(f"第二轮追问：{marker}", "j01-2")
    turn2 = app.wait_turn_end("j01-2", timeout=cx.timeout())
    cx.checks.add(
        "第二轮预备提交仍绑定同一会话且正常收尾",
        str(reply2.get("boundSessionId") or "") == sid
        and reply2.get("submissionId") == "j01-2"
        and turn2.succeeded,
        f"reply={reply2}, status={turn2.status}",
    )

    if not cx.gateway:
        for name in (
            "首轮模型请求携带用户输入且不含历史工具",
            "第二轮模型请求按序携带首轮用户历史",
        ):
            cx.checks.skip(name, "仅离线网关轨可核对请求内容")
        return

    requests = list(env.gateway.requests)
    first_ok = len(requests) >= 1 and marker in _blob(requests[0])
    first_tools = [m for m in (requests[0].get("messages") or []) if m.get("role") == "tool"]
    cx.checks.add(
        "首轮模型请求携带用户输入且不含历史工具",
        first_ok and not first_tools,
        f"requests={len(requests)}, tool_msgs={len(first_tools)}",
    )
    second = requests[1] if len(requests) > 1 else {}
    # 纯 <system-reminder> 用户块不是用户历史,按协议单独忽略;
    # 真实用户消息尾部附带的提醒仍属该用户消息。
    users = [
        m for m in (second.get("messages") or [])
        if m.get("role") == "user"
        and not str(m.get("content") or "").strip().startswith("<system-reminder>")
    ]
    cx.checks.add(
        "第二轮模型请求按序携带首轮用户历史",
        len(users) >= 2
        and marker in json.dumps(users[0], ensure_ascii=False)
        and marker in json.dumps(users[-1], ensure_ascii=False),
        f"users={len(users)}, detail={json.dumps(users, ensure_ascii=False)[:400]}",
    )


PREPARED_FIRST_TURN = lib.Scenario(
    "prepared_first_turn",
    "J01 首轮：prepare_and_submit 绑定与提交回执 + 首轮请求 + 第二轮历史顺序",
    _run_prepared_first_turn,
    effort="low",
)


# ── J02 repair_with_restart ────────────────────────────────────────────────


BUGGY_CALC = "def add(a, b):\n    return a - b\n"
FIXED_CALC = "def add(a, b):\n    return a + b\n"
CALC_TEST = (
    "import calc\n"
    "\n"
    "assert calc.add(2, 3) == 5, 'add(2,3) 应为 5'\n"
    "print('CALC_OK')\n"
)


def _setup_repair_project(ws: str) -> None:
    os.makedirs(ws, exist_ok=True)
    with open(os.path.join(ws, "calc.py"), "w", encoding="utf-8") as handle:
        handle.write(BUGGY_CALC)
    with open(os.path.join(ws, "test_calc.py"), "w", encoding="utf-8") as handle:
        handle.write(CALC_TEST)
    with open(os.path.join(ws, "sentinel.txt"), "w", encoding="utf-8") as handle:
        handle.write("sentinel-unchanged\n")


def _run_repair_with_restart(cx: lib.DesktopCtx) -> None:
    """真实代码修复：初次验收失败 → 读诊断 → 修复 → 独立验收通过 → 重启后复查。"""
    marker = "J02-" + secrets.token_hex(4)

    def router(request: dict, _req_no: int) -> list[dict]:
        blob = _blob(request)
        if "请总结这次修复" in blob:
            return [_text("已按历史完成修复。")]
        # 按已收到的工具回执数量推进固定脚本:失败验收 → 读诊断 → 写入 → 复验 → 收尾。
        tool_results = [m for m in (request.get("messages") or []) if m.get("role") == "tool"]
        step = len(tool_results)
        if step == 0:
            return [_tool("bash", {"command": "python3 test_calc.py"})]
        if step == 1:
            return [_tool("read", {"path": "calc.py"})]
        if step == 2:
            return [_tool("write", {"path": "calc.py", "content": FIXED_CALC})]
        if step == 3:
            return [_tool("bash", {"command": "python3 test_calc.py"})]
        return [_text("修复完成")]

    env = cx.env(
        setup=_setup_repair_project,
        router_override=router if cx.gateway else None,
        gateway_expected_requests=6 if cx.gateway else None,
    )
    app = cx.session(env, label="j02-fix")
    sid = str(app.session_id or "")
    turn = app.turn(
        f"{marker}：请修复 calc.py 的加法缺陷，用 python3 test_calc.py 验证并回复「修复完成」。",
        timeout=cx.timeout(),
    )
    bash_calls = lib.tool_calls_by_name(turn, "bash")
    first_failed = bool(bash_calls) and bool(bash_calls[0].get("is_error"))
    last_ok = len(bash_calls) >= 2 and not bash_calls[-1].get("is_error")
    cx.checks.add(
        "初次验收命令确实失败且修复后再次运行通过",
        turn.succeeded and first_failed and last_ok,
        f"bash_calls={len(bash_calls)}, first_failed={first_failed}, last_ok={last_ok}",
    )

    write_calls = lib.tool_calls_by_name(turn, "write")
    content = cx.read_file(env.ws, "calc.py")
    sentinel = cx.read_file(env.ws, "sentinel.txt")
    cx.checks.add(
        "目标文件被精确修复且写入只发生一次",
        content == FIXED_CALC and len(write_calls) == 1,
        f"writes={len(write_calls)}, content_ok={content == FIXED_CALC}",
    )
    cx.checks.add(
        "未跟踪哨兵文件未被改动",
        sentinel == "sentinel-unchanged\n",
        f"sentinel={sentinel!r}",
    )

    # 独立验收命令：不依赖模型自述，直接在工作区运行测试。
    probe = subprocess.run(
        ["python3", "test_calc.py"],
        cwd=env.ws,
        capture_output=True,
        text=True,
        timeout=60,
    )
    cx.checks.add(
        "独立验收命令在工作区直接通过",
        probe.returncode == 0 and "CALC_OK" in probe.stdout,
        f"rc={probe.returncode}, stdout={probe.stdout.strip()[:80]}",
    )

    # 重启进程复查：同一会话继续提问，历史与新增记录必须绑定新轮次。
    before = len(env.rollout_records(sid))
    app.close()
    app2 = cx.session(env, resume=sid, label="j02-restart")
    turn2 = app2.turn(f"{marker}：请总结这次修复。", timeout=cx.timeout())
    after = env.rollout_records(sid)
    cx.checks.add(
        "重启后同会话追问正常收尾且新增记录绑定新轮次",
        turn2.succeeded and len(after) > before and turn2.turn_id != turn.turn_id,
        f"records {before}->{len(after)}, turns={turn.turn_id}/{turn2.turn_id}",
    )
    if cx.gateway:
        requests = list(env.gateway.requests)
        second = requests[1] if len(requests) > 1 else {}
        cx.checks.add(
            "重启后的请求携带修复历史（工具调用与结果按序可见）",
            "calc.py" in _blob(second) and "test_calc.py" in _blob(second),
            f"requests={len(requests)}",
        )
    else:
        cx.checks.skip("重启后的请求携带修复历史（工具调用与结果按序可见）", "仅离线网关轨可核对请求内容")


REPAIR_WITH_RESTART = lib.Scenario(
    "repair_with_restart",
    "J02 真实修复：初次验收失败 → 读诊断 → 修复 → 独立验收通过 → 重启复查",
    _run_repair_with_restart,
    effort="low",
)


# ── J05 goal_restart_resume ────────────────────────────────────────────────


def _is_judge_request(request: dict) -> bool:
    blob = _blob(request)
    system = json.dumps(request.get("system") or "", ensure_ascii=False)
    return "Judge whether the goal above" in blob or "strict goal-completion verifier" in system


def _run_goal_restart_resume(cx: lib.DesktopCtx) -> None:
    """Goal：预备提交携带目标 → 产物落地并自校验通过 → 重启后从侧车恢复目标。"""
    goal = str(cx.p("goal") or "创建 out.txt")
    verify_cmd = str(cx.p("verify_command") or "test -f out.txt")

    def router(request: dict, _req_no: int) -> list[dict]:
        if _is_judge_request(request):
            return [_text(json.dumps({"verdict": "met", "evidence": ["out.txt 已写入"]}, ensure_ascii=False))]
        if '"role": "tool"' in blob_text(request):
            return [_text("GOAL_MET_DONE: 已创建 out.txt。")]
        return [_tool("write", {"path": "out.txt", "content": "goal verified\n"})]

    env = cx.env(
        router_override=router if cx.gateway else None,
        # 目标模式额外产生一次模型自校验请求(写入 + 自校验 + 收尾)。
        gateway_expected_requests=3 if cx.gateway else None,
    )
    app = cx.session(env, label="j05-goal")
    reply = app.prepare_and_submit(
        f"目标任务：{goal}。请使用 write 工具创建 out.txt（内容为 goal verified），然后简短汇报。",
        "j05-1",
        pre_submit_goal=goal,
    )
    turn = app.wait_turn_end("j05-1", timeout=cx.timeout())
    snapshot = app.invoke("zhuye_goal_snapshot")
    cx.checks.add(
        "prepare_and_submit 携带 Goal 提交并产出目标文件",
        turn.succeeded and cx.exists(env.ws, "out.txt") and bool(reply.get("boundSessionId")),
        f"status={turn.status}, exists={cx.exists(env.ws, 'out.txt')}",
    )
    cx.checks.add(
        "Goal 通过模型自校验与 verify_command 后快照清除",
        snapshot is None,
        f"snapshot={snapshot}",
    )

    # 重启进程：目标侧车应带回可恢复快照，并可经 resume_goal 重新激活。
    sid = str(app.session_id or "")
    app.close()
    app2 = cx.session(env, resume=sid, label="j05-restart")
    bind = app2.bind_info or {}
    recoverable = bind.get("recoverable_goal") or bind.get("recoverableGoal")
    state = (recoverable or {}).get("state") if isinstance(recoverable, dict) else None
    cx.checks.add(
        "重启后绑定回执带出可恢复 Goal 快照",
        bool(state) and bool(state.get("goal")),
        f"recoverable={recoverable}",
    )
    if state:
        restored = app2.resume_goal(state)
        active = app2.invoke("zhuye_goal_snapshot")
        cx.checks.add(
            "resume_goal 依据真实快照重新激活目标",
            isinstance(restored, dict)
            and restored.get("status") == "active"
            and isinstance(active, dict)
            and active.get("status") == "active",
            f"restored={restored}, active={active}",
        )
        app2.invoke("zhuye_exit_goal_mode")
    else:
        cx.checks.add(
            "resume_goal 依据真实快照重新激活目标",
            False,
            "绑定回执缺少可恢复 Goal 快照，无法验证恢复",
        )


GOAL_RESTART_RESUME = lib.Scenario(
    "goal_restart_resume",
    "J05 Goal：预备提交携带目标 → 自校验收口 → 重启后从侧车快照 resume_goal",
    _run_goal_restart_resume,
    effort="low",
)


def blob_text(request: dict) -> str:
    return _blob(request)


# ── J07 concurrent_approval_recovery ──────────────────────────────────────


def _current_user_text(request: dict) -> str:
    """取当前回合最后一条真实用户消息（忽略纯 <system-reminder> 注入块）。

    父回合与子代理共用同一模型端点，请求里同时带父标记与子标记；
    只有按「当前回合的用户消息」判定，才能把父轮与子轮分开驱动。
    """
    texts = []
    for message in (request.get("messages") or []):
        if message.get("role") != "user":
            continue
        content = message.get("content")
        if isinstance(content, list):
            content = "".join(
                str(block.get("text") or "") for block in content if isinstance(block, dict)
            )
        content = str(content or "")
        if content.strip().startswith("<system-reminder>"):
            continue
        texts.append(content)
    return texts[-1] if texts else ""


def _run_concurrent_approval_recovery(cx: lib.DesktopCtx) -> None:
    """J07 多代理：父回合异步并行派两个子代理，一个写入获批、一个被规则拒绝。"""
    extra_toml = (
        '[[permissions.rule]]\n'
        'tool = "write"\n'
        'resource_glob = "*.denied"\n'
        'action = "deny"\n\n'
        '[[permissions.rule]]\n'
        'tool = "write"\n'
        'action = "ask"\n\n'
        '[[subagents]]\n'
        'name = "Explorer"\n'
        'role = "explorer"\n'
        'system_prompt = "执行写入任务"\n'
        'allowed_tools = ["write"]\n\n'
        '[[subagents]]\n'
        'name = "Worker"\n'
        'role = "worker"\n'
        'system_prompt = "执行写入任务"\n'
        'allowed_tools = ["write"]\n'
    )
    counters = {"parent": 0, "approve": 0, "deny": 0}
    lock = threading.Lock()

    def router(request: dict, _req_no: int) -> list[dict]:
        current = _current_user_text(request)
        with lock:
            if "J07_CHILD_APPROVE" in current:
                counters["approve"] += 1
                if counters["approve"] == 1:
                    return [_tool("write", {"path": "child-approved.txt", "content": "approved\n"})]
                return [_text("子代理 A 完成")]
            if "J07_CHILD_DENY" in current:
                counters["deny"] += 1
                if counters["deny"] == 1:
                    return [_tool("write", {"path": "secret.denied", "content": "denied\n"})]
                return [_text("子代理 B 收尾")]
            counters["parent"] += 1
            step = counters["parent"]
            if step == 1:
                return [
                    _tool(
                        "call_explorer",
                        {"prompt": "J07_CHILD_APPROVE: 请写入 child-approved.txt", "mode": "async"},
                    )
                ]
            if step == 2:
                return [
                    _tool(
                        "call_worker",
                        {"prompt": "J07_CHILD_DENY: 请写入 secret.denied", "mode": "async"},
                    )
                ]
            return [_text("两个子代理已派工")]

    env = cx.env(
        extra_toml=extra_toml,
        env_extra={"ZHUYE_APPROVALS": "1"},
        router_override=router if cx.gateway else None,
        # 异步派工的结果回注时机不定，父轮模型调用次数在 4~5 次间浮动；
        # 精确次数改由场景内的次数边界断言给出（见「模型请求次数有界」）。
        gateway_expected_requests=None,
    )
    app = cx.session(env, label="j07-children")
    approvals: list[dict] = []
    turn = app.turn(
        "J07_PARENT_MARK：请并行派 explorer 子代理写入 child-approved.txt，"
        "同时派 worker 子代理写入 secret.denied。",
        timeout=cx.timeout(),
        respond=[lib.on_approval("approve", log=approvals)],
        auto_approve=False,
    )

    if not cx.gateway:
        for name in (
            "两个子代理的审批请求都到达父会话并按路径分别裁决",
            "获批子代理写入落地且被拒子代理零副作用",
            "被拒写入未重复执行且父回合正常收口",
            "子代理身份与结果可独立核对（兄弟任务未被误杀）",
        ):
            cx.checks.skip(name, "真模型轨不保证派工与审批路径")
        return

    approved_tools = {(item.get("kind") or {}).get("tool_name") for item in approvals}
    # 被拒写入必须止步于规则层：不得进入审批路径（派工提示里提到文件名不算）。
    denied_asked = any(
        (item.get("kind") or {}).get("tool_name") == "write"
        and "secret.denied" in json.dumps((item.get("kind") or {}).get("args") or {}, ensure_ascii=False)
        for item in approvals
    )
    cx.checks.add(
        "两个子代理的审批请求都到达父会话并按路径分别裁决",
        {"call_explorer", "call_worker", "write"} <= approved_tools and not denied_asked,
        f"approvals={len(approvals)}, tools={sorted(t for t in approved_tools if t)}, "
        f"denied_asked={denied_asked}",
    )
    cx.checks.add(
        "获批子代理写入落地且被拒子代理零副作用",
        cx.exists(env.ws, "child-approved.txt") and not cx.exists(env.ws, "secret.denied"),
        f"approved_exists={cx.exists(env.ws, 'child-approved.txt')}, "
        f"denied_exists={cx.exists(env.ws, 'secret.denied')}",
    )
    requests = list(env.gateway.requests)
    cx.checks.add(
        "模型请求次数有界（父轮 4~5 次 + 两个子代理各 2 次）",
        6 <= len(requests) <= 12,
        f"requests={len(requests)}",
    )
    worker_write_ends = [
        msg
        for msg in turn._msgs("subagent_progress")
        if msg.get("role") == "worker"
        and msg.get("kind") == "tool_end"
        and str(msg.get("text") or "").startswith("write")
    ]
    cx.checks.add(
        "被拒写入未重复执行且父回合正常收口",
        turn.succeeded and len(worker_write_ends) == 1,
        f"worker_write_ends={len(worker_write_ends)}, status={turn.status}",
    )
    query = str(app.invoke("zhuye_query_subagents"))
    status_evt = app.wait(
        lambda e: lib.etype(e) == "subagent_status" and e.get("id") == query,
        timeout=30.0,
        what="subagent_status",
    )
    children = lib._msg(status_evt).get("children") or []
    states = {str(child.get("role")): str(child.get("state")) for child in children}
    cx.checks.add(
        "子代理身份与结果可独立核对（兄弟任务未被误杀）",
        len(children) >= 2
        and states.get("explorer") == "completed"
        and states.get("worker") in ("completed", "failed"),
        f"children={len(children)}, states={states}",
    )


CONCURRENT_APPROVAL_RECOVERY = lib.Scenario(
    "concurrent_approval_recovery",
    "J07 多代理：父回合异步并行派工，一子代理写入获批、一子代理被规则拒绝",
    _run_concurrent_approval_recovery,
    effort="low",
)


# ── J09 crash_pending_approval ────────────────────────────────────────────


def _run_crash_pending_approval(cx: lib.DesktopCtx) -> None:
    """审批挂起时强杀进程：重启后不得自动执行未决工具，历史仍可继续。"""
    marker = "J09-" + secrets.token_hex(4)

    def router(request: dict, _req_no: int) -> list[dict]:
        blob = _blob(request)
        # 用唯一标记区分续做请求：系统提示里出现「继续」等常用词，不能拿来做分支依据。
        if "J09_CONTINUE_MARK" in blob:
            return [_text("已在新进程继续，历史保留。")]
        if '"role": "tool"' in blob:
            return [_text("写入已被处理。")]
        # bash 写入在 prompt 审批档必然挂起等待裁决（write 工具在同档可直接放行）。
        return [_tool("bash", {"command": "echo should-not-exist > pending.txt"})]

    env = cx.env(
        env_extra={"ZHUYE_APPROVALS": "1"},
        router_override=router if cx.gateway else None,
        gateway_expected_requests=2 if cx.gateway else None,
    )
    app = cx.session(env, label="j09-crash")
    sid = str(app.session_id or "")
    # prompt 审批档：写入必须挂起等待裁决，强杀才有未决工具可验证。
    sub_id = app.submit_user_input(
        f"{marker}：请用 bash 写入 pending.txt",
        thread_settings={"approval_policy": "prompt"},
    )
    app.wait(
        lambda e: lib.etype(e) == "approval_request" and e.get("id") == sub_id,
        cx.timeout(),
        what="approval_request",
        auto_approve=False,
    )
    cx.checks.add(
        "审批挂起时写入零副作用",
        not cx.exists(env.ws, "pending.txt"),
        f"exists={cx.exists(env.ws, 'pending.txt')}",
    )

    app.kill()
    records = env.rollout_records(sid)
    cx.checks.add(
        "强杀后首轮输入已落盘",
        any(marker in json.dumps(record, ensure_ascii=False) for record in records),
        f"records={len(records)}",
    )

    app2 = cx.session(env, resume=sid, label="j09-restart")
    turn2 = app2.turn(f"{marker}：J09_CONTINUE_MARK 继续", timeout=cx.timeout())
    cx.checks.add(
        "重启后未自动执行未决写入且新回合正常收尾",
        turn2.succeeded and not cx.exists(env.ws, "pending.txt"),
        f"status={turn2.status}, exists={cx.exists(env.ws, 'pending.txt')}",
    )
    if cx.gateway:
        requests = list(env.gateway.requests)
        second = requests[1] if len(requests) > 1 else {}
        cx.checks.add(
            "重启后的请求携带首轮用户输入历史",
            marker in _blob(second),
            f"requests={len(requests)}",
        )
    else:
        cx.checks.skip("重启后的请求携带首轮用户输入历史", "仅离线网关轨可核对请求内容")


CRASH_PENDING_APPROVAL = lib.Scenario(
    "crash_pending_approval",
    "J09 崩溃恢复：审批挂起时强杀，重启后不重放未决工具且历史可继续",
    _run_crash_pending_approval,
    effort="low",
)


# ── 贯穿任务 1：计划 → 批准 → 修复 → 压缩 → 重启复查 ────────────────────────


def _run_spanning_plan_repair_restart(cx: lib.DesktopCtx) -> None:
    """贯穿任务：提出修复计划并获批、按计划修复、手动压缩、重启后复查 Git 与历史。"""
    marker = "SPAN-" + secrets.token_hex(4)

    def router(request: dict, _req_no: int) -> list[dict]:
        blob = _blob(request)
        if "保留 calc.py 修复结论" in blob:
            return [_text("压缩摘要：calc.py 已修复，test_calc.py 通过。")]
        if "复查 calc.py" in blob:
            return [_text("已复查：calc.py 为修复版本。")]
        steps = len([m for m in (request.get("messages") or []) if m.get("role") == "tool"])
        if steps == 0:
            return [_tool("ExitPlanMode", {"markdown": "# 修复计划\n\n1. 运行 test_calc.py 复现失败\n2. 读 calc.py 并修复\n3. 再次运行 test_calc.py 验收"})]
        if steps == 1:
            return [_tool("bash", {"command": "python3 test_calc.py"})]
        if steps == 2:
            return [_tool("read", {"path": "calc.py"})]
        if steps == 3:
            return [_tool("write", {"path": "calc.py", "content": FIXED_CALC})]
        if steps == 4:
            return [_tool("bash", {"command": "python3 test_calc.py"})]
        return [_text("修复完成")]

    env = cx.env(
        setup=_setup_repair_project,
        router_override=router if cx.gateway else None,
    )
    app = cx.session(env, label="span-plan")
    sid = str(app.session_id or "")
    app.set_permission_mode("plan")
    plans: list[dict] = []
    turn = app.turn(
        f"{marker}：请先给出修复 calc.py 加法缺陷的计划，获批后按计划修复并用 test_calc.py 验收。",
        timeout=cx.timeout(),
        respond=[lib.on_plan_ready("auto_mode", log=plans)],
    )
    content = cx.read_file(env.ws, "calc.py")
    cx.checks.add(
        "计划获批后按计划修复并通过独立验收",
        bool(plans)
        and turn.succeeded
        and content == FIXED_CALC
        and _acceptance_ok(env.ws),
        f"plans={len(plans)}, status={turn.status}, content_ok={content == FIXED_CALC}",
    )

    compact_id = str(app.invoke("zhuye_compact", {"instructions": "保留 calc.py 修复结论"}))
    ack = app.wait(
        lambda e: e.get("id") == compact_id and lib.etype(e) == "context_compacted",
        timeout=30.0,
        what="zhuye_compact 事件确认",
    )
    cx.checks.add(
        "手动压缩受理并回执 context_compacted",
        bool(ack),
        f"compact_id={compact_id}",
    )

    before = len(env.rollout_records(sid))
    app.close()
    app2 = cx.session(env, resume=sid, label="span-restart")
    turn2 = app2.turn(f"{marker}：请复查 calc.py 的修复状态。", timeout=cx.timeout())
    after = env.rollout_records(sid)
    cx.checks.add(
        "重启后同一会话可继续且新增记录绑定新轮次",
        turn2.succeeded and len(after) > before and turn2.turn_id != turn.turn_id,
        f"records {before}->{len(after)}, turns={turn.turn_id}/{turn2.turn_id}",
    )
    cx.checks.add(
        "重启后工作区产物与独立验收仍然成立",
        cx.read_file(env.ws, "calc.py") == FIXED_CALC and _acceptance_ok(env.ws),
        "calc.py 内容或独立验收失败",
    )


def _acceptance_ok(ws: str) -> bool:
    """独立验收命令：不依赖模型自述，直接在工作区运行测试。"""
    try:
        probe = subprocess.run(
            ["python3", "test_calc.py"],
            cwd=ws,
            capture_output=True,
            text=True,
            timeout=60,
        )
    except (OSError, subprocess.SubprocessError):
        return False
    return probe.returncode == 0 and "CALC_OK" in probe.stdout


SPANNING_PLAN_REPAIR_RESTART = lib.Scenario(
    "spanning_plan_repair_restart",
    "贯穿任务：计划审批 → 修复 → 手动压缩 → 重启复查历史与产物",
    _run_spanning_plan_repair_restart,
    effort="low",
)


# ── 贯穿任务 2：审批挂起 → 模型热切 → 断流 → 中断续做 ──────────────────────


def _run_spanning_approval_switch_break(cx: lib.DesktopCtx) -> None:
    """贯穿任务：A 的子代理等待写入批准，B 热切模型并完成，A 恢复后断流，用户中断再续做。"""
    marker = "SPAN2-" + secrets.token_hex(4)
    state = {"parent": 0, "child": 0, "broke": False}
    lock = threading.Lock()
    approvals: list[dict] = []
    pending_write: list[str] = []

    def router(request: dict, _req_no: int) -> list[dict]:
        current = _current_user_text(request)
        with lock:
            if "SPAN2_CHILD" in current:
                state["child"] += 1
                if state["child"] == 1:
                    return [_tool("write", {"path": "span-child.txt", "content": "child wrote\n"})]
                return [_text("子代理写完并收尾。")]
            if "SPAN2_INTERRUPT" in current:
                # 挂起态：请求已到达网关但响应被扣住，等待用户中断。
                return [{"type": "hang", "reply": _text("HANG_RELEASED")}]
            state["parent"] += 1
            step = state["parent"]
            if step == 1:
                return [
                    _tool(
                        "call_explorer",
                        {"prompt": "SPAN2_CHILD: 请写入 span-child.txt", "mode": "async"},
                    )
                ]
            if step == 2 and not state["broke"]:
                # 阶段 3：A 恢复后立刻发生断流，失败必须对用户可见。
                state["broke"] = True
                return [{"type": "disconnect", "phase": "before"}]
            return [_text("A 已收尾。")]

    extra_toml = (
        '[[permissions.rule]]\n'
        'tool = "write"\n'
        'action = "ask"\n\n'
        '[[subagents]]\n'
        'name = "Explorer"\n'
        'role = "explorer"\n'
        'system_prompt = "执行写入任务"\n'
        'allowed_tools = ["write"]\n'
    )
    alt_gw = None
    if cx.gateway:
        from desktop_gateway import DesktopScriptedGateway

        alt_gw = DesktopScriptedGateway(
            dialect="openai",
            script=[_text("会话 B 已切换到备用模型组并完成。")],
            strict=True,
            expected_requests=1,
        )
    env = cx.env(
        extra_toml=extra_toml,
        env_extra={"ZHUYE_APPROVALS": "1"},
        router_override=router if cx.gateway else None,
        extra_groups=(
            [{"id": "alt", "endpoint": "openai", "api_key": "", "base_url": alt_gw.base_url,
              "model": "alt-model-2"}] if cx.gateway else None
        ),
        extra_gateways=[alt_gw] if cx.gateway else None,
    )
    app = cx.session(env, label="span2")
    sid_a = str(app.session_id or "")

    def approval_handler(app_: lib.DesktopApp, evt: dict) -> bool:
        """派工审批立即放行；子代理写入审批先挂起，等阶段 3 再裁决。"""
        if lib.etype(evt) != "approval_request":
            return False
        msg = lib._msg(evt)
        kind = msg.get("kind") or {}
        tool = kind.get("tool_name")
        request_id = str(msg.get("request_id") or "")
        approvals.append(msg)
        if tool == "write":
            pending_write.append(request_id)
            return True
        app_.invoke("zhuye_tool_approval", {"id": request_id, "decision": "approve"})
        return True

    # 阶段 1：A 派工，子代理的写入审批挂起，父回合不得收口。
    sub_a = app.submit_user_input(
        f"{marker} SPAN2_A：请派 explorer 子代理写入 span-child.txt。"
    )
    app.wait(
        lambda e: lib.etype(e) == "approval_request"
        and (lib._msg(e).get("kind") or {}).get("tool_name") == "write",
        cx.timeout(),
        respond=[approval_handler],
        what="子代理写入审批挂起",
        auto_approve=False,
    )
    a_types = [lib.etype(e) for e in app.scoped_events(sid_a)]
    cx.checks.add(
        "子代理写入审批挂起期间父回合不收口",
        bool(pending_write) and not any(t in lib.TURN_TERMINAL for t in a_types),
        f"pending={len(pending_write)}, types={a_types[-3:]}",
    )

    # 阶段 2：B 切到备用模型组热切模型并独立完成，A 不被取消。
    if cx.gateway:
        app.switch_active_group("alt")
        sid_b = str(app.invoke("zhuye_create_session"))
        app.invoke("zhuye_bind_session", {"id": sid_b})
        sub_b = app.prepare_and_submit("SPAN2_B：会话 B 的独立回合。", "span2-b", target_session_id=sid_b)
        turn_b = app.wait_turn_end("span2-b", timeout=cx.timeout())
        cx.checks.add(
            "B 热切模型组后独立完成且 A 未被取消",
            turn_b.succeeded
            and len(alt_gw.requests) == 1
            and alt_gw.requests[-1].get("model") == "alt-model-2"
            and not any(t in lib.TURN_TERMINAL for t in a_types),
            f"b_status={turn_b.status}, alt_reqs={len(alt_gw.requests)}, "
            f"alt_model={alt_gw.requests[-1].get('model') if alt_gw.requests else None}",
        )
        app.switch_active_group("e2e")
        # 切回 A 会话：挂起的写入审批随会话一起恢复，随后才能裁决。
        app.invoke("zhuye_bind_session", {"id": sid_a})

    # 阶段 3：裁决挂起的写入 → 子代理落地 → A 恢复后发生断流。
    for request_id in pending_write:
        app.invoke("zhuye_tool_approval", {"id": request_id, "decision": "approve"})
    app.wait(
        lambda e: lib.etype(e) == "subagent_progress"
        and lib._msg(e).get("kind") == "tool_end",
        cx.timeout(),
        respond=[approval_handler],
        what="子代理写入完成",
        auto_approve=False,
    )
    cx.checks.add(
        "裁决后子代理写入落地",
        cx.exists(env.ws, "span-child.txt"),
        f"exists={cx.exists(env.ws, 'span-child.txt')}",
    )
    turn_a = app.wait_turn_end(sub_a, timeout=cx.timeout(), expected="any", auto_approve=False)
    a_events = [lib.etype(e) for e in app.scoped_events(sid_a)]
    visible = [t for t in a_events if t in ("error", "stream_error")]
    cx.checks.add(
        "A 恢复后断流失败可见且宿主仍然存活",
        bool(visible) or turn_a.status != "success",
        f"status={turn_a.status}, visible={visible}",
    )

    # 阶段 4：用户中断挂起回合，随后同一会话可继续。
    if cx.gateway:
        env.gateway.arm_hang()
    sub_i = app.submit_user_input(f"{marker} SPAN2_INTERRUPT：请长时间思考。")
    started = app.wait(
        lambda e: lib.etype(e) == "turn_started" and e.get("id") == sub_i,
        cx.timeout(),
        what="待中断轮次启动",
    )
    turn_id = lib._msg(started).get("turn_id")
    app.invoke("zhuye_interrupt")
    aborted = app.wait(
        lambda e: lib.etype(e) == "turn_aborted" and lib._msg(e).get("turn_id") == turn_id,
        60.0,
        what="turn_aborted",
    )
    reason = lib._msg(aborted).get("reason") or {}
    reason_type = reason.get("type") if isinstance(reason, dict) else reason
    if cx.gateway:
        env.gateway.release()
    cx.checks.add(
        "用户中断挂起回合产生 turn_aborted(user_interrupt)",
        reason_type == "user_interrupt",
        f"reason={reason}",
    )
    nxt = app.turn(f"{marker} SPAN2_AFTER：中断后请简短确认。", timeout=cx.timeout())
    cx.checks.add(
        "中断后同一会话可继续并正常收尾",
        nxt.succeeded,
        f"status={nxt.status}",
    )


SPANNING_APPROVAL_SWITCH_BREAK = lib.Scenario(
    "spanning_approval_switch_break",
    "贯穿任务：子代理审批挂起 → 模型热切 → 断流 → 中断续做",
    _run_spanning_approval_switch_break,
    effort="low",
)


SCENARIOS = [
    PREPARED_FIRST_TURN,
    REPAIR_WITH_RESTART,
    GOAL_RESTART_RESUME,
    CONCURRENT_APPROVAL_RECOVERY,
    CRASH_PENDING_APPROVAL,
    SPANNING_PLAN_REPAIR_RESTART,
    SPANNING_APPROVAL_SWITCH_BREAK,
]