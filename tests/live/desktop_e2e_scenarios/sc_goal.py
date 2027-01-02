"""goal 组场景：桌面端 Goal 模式开关、实时快照与双因子（模型自校验 + verify_command）闭环。

- `goal_met_and_snapshot`: `zhuye_enter_goal_mode` → `zhuye_goal_snapshot` 活跃快照 →
  产物落地 + structured_output(met) + verify_command 通过 → 快照自动归零；
- `goal_unmet_blocked_budget`: verify_command 失败/unmet 续作状态累积 → `zhuye_exit_goal_mode`
  退出清理；随后 `tokenBudget=1` 触发 `budget_limited` 终态并校验快照字段。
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


def _wait_snapshot(app: lib.DesktopApp, pred, *, timeout: float = 20.0, what: str = "goal_snapshot"):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        last = app.invoke("zhuye_goal_snapshot")
        if pred(last):
            return last
        time.sleep(0.05)
    raise lib.WaitTimeout(f"等待「{what}」超时，最后快照: {last!r}")


def _persisted_goal(env: lib.DesktopEnv, sid: str) -> dict | None:
    path = os.path.join(env.zhuye_home, "sessions", "_goals", f"{sid}.goal")
    if not os.path.isfile(path):
        return None
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def _is_judge_request(request: dict) -> bool:
    sys_blob = json.dumps(request.get("system") or "", ensure_ascii=False)
    msgs_blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
    return "Judge whether the goal above" in msgs_blob or "strict goal-completion verifier" in sys_blob


# ── 1) goal_met_and_snapshot ─────────────────────────────────────────────────


def _run_goal_met_snapshot(cx: lib.DesktopCtx) -> None:
    goal = str(cx.p("goal") or "创建 out.txt")
    verify_cmd = str(cx.p("verify_command") or "test -f out.txt")

    def router(request: dict, _req_no: int) -> list[dict]:
        if _is_judge_request(request):
            return [_text(json.dumps({"verdict": "met", "evidence": ["out.txt 已写入"]}, ensure_ascii=False))]
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if "wrote out.txt" in blob or '"role": "tool"' in blob:
            return [_text("GOAL_MET_DONE: 已创建 out.txt。")]
        return [_tool("write", {"path": "out.txt", "content": "goal verified\n"})]

    env = cx.env(router_override=router if cx.gateway else None)
    app = cx.session(env)

    initial_snap = app.invoke("zhuye_goal_snapshot")
    cx.checks.add("初始无活跃目标时 zhuye_goal_snapshot 为 null", initial_snap is None, f"snap={initial_snap}")

    app.invoke(
        "zhuye_enter_goal_mode",
        {"goal": goal, "verifyCommand": verify_cmd, "tokenBudget": 50000},
    )
    active_snap = _wait_snapshot(
        app,
        lambda s: isinstance(s, dict) and s.get("goal") == goal and s.get("status") == "active",
        what="goal active snapshot",
    )
    cx.checks.add(
        "zhuye_enter_goal_mode 后 zhuye_goal_snapshot 显式激活",
        active_snap.get("goal") == goal and active_snap.get("status") == "active",
        f"snap={active_snap}",
    )

    t1 = app.turn(
        f"目标任务：{goal}。请使用 write 工具在当前工作区创建 out.txt（内容为 goal verified），然后简短汇报。",
        timeout=cx.timeout(),
    )
    if not cx.gateway and not cx.exists(env.ws, "out.txt"):
        t1 = app.turn("请立刻调用 write 创建 out.txt。", timeout=cx.timeout())

    if cx.exists(env.ws, "out.txt"):
        cleared_snap = _wait_snapshot(app, lambda s: s is None, timeout=20.0, what="goal met 清除快照")
    else:
        cleared_snap = app.invoke("zhuye_goal_snapshot")

    cx.checks.add(
        "Goal 模式产物落地且通过模型自校验 + verify_command 后快照清除",
        t1.succeeded and cx.exists(env.ws, "out.txt") and cleared_snap is None,
        f"exists={cx.exists(env.ws, 'out.txt')}, final_snap={cleared_snap}",
    )


GOAL_MET_SNAPSHOT = lib.Scenario(
    "goal_met_and_snapshot",
    "zhuye_enter_goal_mode + zhuye_goal_snapshot + 模型校验与 verify_command 双通过后清快照",
    _run_goal_met_snapshot,
    effort="medium",
)


# ── 2) goal_unmet_blocked_budget ─────────────────────────────────────────────


def _run_goal_unmet_blocked_budget(cx: lib.DesktopCtx) -> None:
    goal = str(cx.p("goal") or "做一个长期任务")
    budget = int(cx.p("token_budget", 1))

    # A) verify_command=false → met 模型判定仍被命令拒绝（command_passed=False, status=active），再手动 exit_goal_mode
    def unmet_router(request: dict, _req_no: int) -> list[dict]:
        if _is_judge_request(request):
            return [_text(json.dumps({"verdict": "met", "evidence": ["self check"]}, ensure_ascii=False))]
        return [_text("尝试完成，但验证命令未过。")]

    env_a = cx.env(router_override=unmet_router if cx.gateway else None)
    app_a = cx.session(env_a, label="goal-unmet")

    app_a.invoke(
        "zhuye_enter_goal_mode",
        {"goal": goal, "verifyCommand": "false", "tokenBudget": 50000},
    )
    _wait_snapshot(app_a, lambda s: isinstance(s, dict) and s.get("status") == "active", what="goal active")
    app_a.turn("请汇报当前进度。", timeout=cx.timeout())

    snap_after_fail = _wait_snapshot(
        app_a,
        lambda s: s is None or isinstance(s, dict),
        what="goal 自动续作收敛",
    )
    persisted = _persisted_goal(env_a, str(app_a.session_id)) or {}
    goal_state = persisted.get("state") or {}
    turns = goal_state.get("turns") or []
    cmd_failed_recorded = bool(turns) and turns[0].get("command_passed") is False
    verdict_met = bool(turns) and (turns[0].get("verdict") or {}).get("verdict") == "met"
    converged = (persisted.get("stop_code") == "GOAL_NO_PROGRESS"
                 and (goal_state.get("turn_count") or 0) >= 1
                 and (snap_after_fail is None or snap_after_fail.get("status") == "blocked"))
    cx.checks.add(
        "verify_command=false 阻止 Goal 收口并记录 command_passed=false",
        verdict_met and cmd_failed_recorded and converged,
        f"snap={snap_after_fail}, stop={persisted.get('stop_code')}, turns={turns[:1]}",
    )

    app_a.invoke("zhuye_exit_goal_mode")
    after_exit = _wait_snapshot(app_a, lambda s: s is None, what="zhuye_exit_goal_mode 清空")
    exited = _persisted_goal(env_a, str(app_a.session_id)) or {}
    cx.checks.add(
        "zhuye_exit_goal_mode 主动退出后快照清空",
        after_exit is None and exited.get("state", {}).get("status") != "active",
        f"snap={after_exit}, stop={exited.get('stop_code')}",
    )

    # B) tokenBudget=1 触发 budget_limited 终态（上游在终态后自动清快照为 null，span 日志记为 budget_limited）
    def budget_router(request: dict, _req_no: int) -> list[dict]:
        if _is_judge_request(request):
            return [_text(json.dumps({"verdict": "unmet", "remaining": ["尚未完成"]}, ensure_ascii=False))]
        return [_text("消耗超出微小预算的回复。")]

    env_b = cx.env(
        extra_toml="[telemetry]\nenabled = true\n",
        router_override=budget_router if cx.gateway else None,
        usage_override={"prompt_tokens": 120, "completion_tokens": 40} if cx.gateway else None,
    )
    app_b = cx.session(env_b, label="goal-budget")
    app_b.invoke(
        "zhuye_enter_goal_mode",
        {"goal": goal, "verifyCommand": "false", "tokenBudget": budget},
    )
    _wait_snapshot(app_b, lambda s: isinstance(s, dict) and s.get("goal") == goal, what="budget goal active")
    t_b = app_b.turn("执行第 1 步，尽量消耗 token 预算。", timeout=cx.timeout())
    snap_b = _wait_snapshot(
        app_b,
        lambda s: s is None or (isinstance(s, dict) and s.get("status") == "budget_limited"),
        what="budget goal 终态清快照",
    )
    span_files = app_b.invoke("zhuye_list_span_logs", {"days": 2}) or []
    verified_spans = []
    if span_files:
        day = str(span_files[0].get("day") or "")
        for _ in range(20):
            spans = app_b.invoke("zhuye_read_span_log", {"day": day, "sessionId": app_b.session_id}) or []
            verified_spans = [sp for sp in spans if sp.get("event") == "goal.turn.verified"]
            if verified_spans:
                break
            time.sleep(0.05)
    budget_hit = (snap_b is None or snap_b.get("status") == "budget_limited") and (
        any("budget_limited" in json.dumps(sp) for sp in verified_spans) if cx.gateway else True
    )
    cx.checks.add(
        f"tokenBudget={budget} 触发 budget_limited 终态清快照并记入 goal.turn.verified span",
        t_b.terminal is not None and budget_hit,
        f"snap={snap_b}, verified_spans={verified_spans[:1]}",
    )
    if snap_b is not None:
        app_b.invoke("zhuye_exit_goal_mode")


GOAL_UNMET_BLOCKED_BUDGET = lib.Scenario(
    "goal_unmet_blocked_budget",
    "verify_command 拒绝 → zhuye_exit_goal_mode 退出 → tokenBudget=1 触发 budget_limited",
    _run_goal_unmet_blocked_budget,
    effort="low",
)


SCENARIOS = [
    GOAL_MET_SNAPSHOT,
    GOAL_UNMET_BLOCKED_BUDGET,
]
