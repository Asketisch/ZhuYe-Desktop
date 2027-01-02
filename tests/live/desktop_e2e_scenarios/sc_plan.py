"""plan 组场景：桌面端 Plan 审批流与只读门控的全链路回归。

- `plan_dev_commit`: zhuye_set_permission_mode(plan) → zhuye_submit([task]) → plan_ready →
  zhuye_plan_approval(auto_mode) → 开发 + 沙箱内 git init/add/commit → continue_prompt 收尾 →
  验收产物与提交主题（完全接管原 ipc_live_cli_e2e.rs 的桌面回归点）；
- `plan_revise`: plan_ready → zhuye_plan_approval(revise) → plan_rejected + 保持 plan →
  按反馈修订生成新 plan_id → 批准开发；
- `plan_readonly_and_dynamic`: Plan 模式只读写拦截 + PlanWrite 草稿事件 +
  zhuye_enter_plan_mode / zhuye_exit_plan_mode + 换绑会话后已决 plan gate 不复活（resolved_plan_gates）。
"""

from __future__ import annotations

import subprocess

import desktop_e2e_lib as lib

README = """# 烽火 Fanfire

烽火是一个（虚构的）高性能日志采集器，单二进制、零依赖、吞吐 100 万行/秒。

## 特性
- 单二进制分发，开箱即用
- 内存占用 < 30MB
- 内置 Prometheus 指标端点

## 快速开始
fanfire --config fanfire.toml
"""

COMMIT_SUBJECT = "feat: 烽火介绍单页"


def _setup(ws: str) -> None:
    with open(f"{ws}/README.md", "w", encoding="utf-8") as f:
        f.write(README)


def _mode_flow(turn: lib.Turn) -> list[str]:
    return [f"{m.get('from')}→{m.get('to')}" for m in turn._msgs("permission_mode_changed")]


def _has_commit(ws: str, subject: str) -> bool:
    try:
        out = subprocess.run(
            ["git", "-C", ws, "log", "--format=%s"],
            capture_output=True,
            text=True,
            timeout=20,
        )
    except (OSError, subprocess.TimeoutExpired):
        return False
    return out.returncode == 0 and subject in out.stdout.splitlines()


# ── 1) plan_dev_commit ───────────────────────────────────────────────────────


def _task_fields(cx: lib.DesktopCtx) -> dict:
    task = cx.cfg.get("task") or {}
    return {
        "prompt": cx.p("prompt") or task.get("prompt") or "",
        "continue_prompt": cx.p("continue_prompt") or task.get("continue_prompt") or "",
        "expect_artifact": cx.p("expect_artifact") or task.get("expect_artifact") or "index.html",
        "expect_commit": cx.p("expect_commit_subject")
        or task.get("expect_commit_subject")
        or COMMIT_SUBJECT,
    }


def _run_plan_dev(cx: lib.DesktopCtx) -> None:
    fields = _task_fields(cx)
    artifact = fields["expect_artifact"]
    subject = fields["expect_commit"]
    # 规划期消耗 3 步 + 执行期消耗 6 步 = 9 步 > 8：不重置必超限，重置后执行期 6 <= 8 且 remaining=3 > 2。
    env = cx.env(setup=_setup, max_iterations=8 if cx.gateway else None)
    app = cx.session(env)
    app.set_permission_mode("plan")

    plans: list[dict] = []
    approve = lib.on_plan_ready("auto_mode", log=plans)

    turns = [app.turn(fields["prompt"], timeout=cx.timeout(), respond=[approve])]

    cx.checks.add("会话以真实模型就绪", bool(app.model) and app.model != "stub/test", f"model={app.model}")

    # 弱模型收尾未调 ExitPlanMode 时：先在 plan 模式催稿，不中再走 zhuye_exit_plan_mode 兜底。
    if not plans and not cx.gateway:
        nudge = "请把方案整理为正式计划并调用 ExitPlanMode 工具提交，不要开始写代码。"
        turns.append(app.turn(nudge, timeout=cx.timeout(), respond=[approve]))
        if not plans:
            app.invoke("zhuye_exit_plan_mode")
            app.wait_or_seen(lambda e: lib.etype(e) == "plan_ready", 30.0, respond=[approve], what="plan_ready")
            plans = [lib._msg(e) for e in app.scoped_events() if lib.etype(e) == "plan_ready"]

    markdown = (plans[0].get("markdown") or "") if plans else ""
    cx.checks.add(
        "plan 正式产出(markdown 非空)",
        bool(plans) and bool(markdown.strip()),
        f"plan_ready 事件数={len(plans)}, markdown 字符数={len(markdown)}, plan_step={any(lib.etype(e)=='plan_step' for e in app.events)}",
    )

    all_approved = [m for t in turns for m in t._msgs("plan_approved")] + [
        lib._msg(e) for e in app.scoped_events() if lib.etype(e) == "plan_approved"
    ]
    all_modes = [f"{m.get('from')}→{m.get('to')}" for m in [lib._msg(e) for e in app.scoped_events() if lib.etype(e) == "permission_mode_changed"]]
    # 上游已将 AcceptEdits 并入 Auto（plan_mode.rs「use auto mode」切默认档），批准后应落在 plan→auto。
    cx.checks.add(
        "zhuye_plan_approval(auto_mode) 生效切到 auto 默认档",
        bool(all_approved) and any(m.endswith("→auto") for m in all_modes),
        f"plan_approved={len(all_approved)}, 权限切换={all_modes}",
    )

    max_continue = int(cx.p("max_continue_turns", 2))
    while (
        len(turns) <= max_continue
        and turns[-1].succeeded
        and not (cx.exists(env.ws, artifact) and _has_commit(env.ws, subject))
    ):
        turns.append(app.turn(fields["continue_prompt"], timeout=cx.timeout()))

    codes = sorted({c for t in turns for c in t.error_codes if c in lib.FATAL_CODES})
    cx.checks.add("全程无结构性错误", not codes, f"错误码={codes}" if codes else "无")
    cx.checks.add(f"产物存在({artifact})", cx.exists(env.ws, artifact), f"路径={artifact}")
    committed = _has_commit(env.ws, subject)
    cx.checks.add(
        "沙箱内 git init/add/commit 成功(归属快照回归点)",
        committed,
        f"git log 命中「{subject}」" if committed else f"未找到提交「{subject}」",
    )
    if cx.gateway:
        readme_after = open(f"{env.ws}/README.md", encoding="utf-8").read()
        call_map = {
            lib._msg(ev).get("call_id"): lib._msg(ev).get("tool_name")
            for ev in turns[0].events
            if lib.etype(ev) == "tool_call_begin"
        }
        edit_ends = [r for r in turns[0].tool_results() if call_map.get(r["call_id"]) == "edit"]
        cx.checks.add(
            "Plan 紧预算(max_iterations=8)批准后重置计数且不提前截断",
            turns[0].succeeded and turns[0].status == "success",
            f"status={turns[0].status}, error_codes={turns[0].error_codes}",
        )
        cx.checks.add(
            "同批多次 edit 同一文件全部成功(read_before_edit 刷新 mtime)",
            len(edit_ends) == 2
            and all(not r["is_error"] for r in edit_ends)
            and "烽火是一款" in readme_after
            and "即装即用" in readme_after,
            f"edit_count={len(edit_ends)}, errors={[r['is_error'] for r in edit_ends]}",
        )


def _gw_plan_dev(params: dict) -> list[dict]:
    subject = params.get("expect_commit_subject") or COMMIT_SUBJECT
    return [
        {"type": "tool_call", "name": "read", "args": {"path": "README.md"}},
        {
            "type": "tool_call",
            "name": "PlanWrite",
            "args": {"path": "fanfire.md", "content": "# 烽火引入计划\n\n1. 更新 README 并创建 index.html\n2. git init 并提交"},
        },
        {
            "type": "tool_call",
            "name": "ExitPlanMode",
            "args": {"markdown": "# 烽火引入计划\n\n1. 更新 README 并创建 index.html\n2. git init 并提交"},
        },
        {
            "type": "tool_batch",
            "calls": [
                {
                    "name": "edit",
                    "args": {"path": "README.md", "old_string": "烽火是一个", "new_string": "烽火是一款"},
                },
                {
                    "name": "edit",
                    "args": {"path": "README.md", "old_string": "开箱即用", "new_string": "即装即用"},
                },
            ],
        },
        {
            "type": "tool_call",
            "name": "write",
            "args": {"path": "index.html", "content": "<!doctype html><title>烽火 Fanfire</title>"},
        },
        {"type": "tool_call", "name": "bash", "args": {"command": "git init -b main"}},
        {"type": "tool_call", "name": "bash", "args": {"command": "git add README.md index.html"}},
        {
            "type": "tool_call",
            "name": "bash",
            "args": {
                "command": (
                    "git -c user.name=e2e -c user.email=e2e@example.com "
                    f"commit -m '{subject}'"
                )
            },
        },
        {"type": "text", "text": "站点已创建并提交完成。"},
    ]


PLAN_DEV_COMMIT = lib.Scenario(
    "plan_dev_commit",
    "plan → zhuye_plan_approval(auto_mode) → 开发 → 沙箱 git commit 全链路",
    _run_plan_dev,
    effort="xhigh",
    defaults={"max_continue_turns": 2},
    gateway_script=_gw_plan_dev,
)


# ── 2) plan_revise ───────────────────────────────────────────────────────────

REVISE_PROMPT = "为产品创建 a.txt（内容 hello）。先给出计划，不要直接动手。"
REVISE_FEEDBACK = "不要创建 a.txt。改为创建 b.txt（内容 revised）。其余不变，重新提交计划。"


def _run_plan_revise(cx: lib.DesktopCtx) -> None:
    env = cx.env(setup=_setup)
    app = cx.session(env)
    app.set_permission_mode("plan")

    plans: list[dict] = []
    rejected: list[dict] = []

    def note_reject(_app: lib.DesktopApp, evt: dict) -> bool:
        if lib.etype(evt) == "plan_rejected":
            rejected.append(lib._msg(evt))
        return False

    revise = lib.on_plan_ready("revise", log=plans)
    first = app.turn(cx.p("prompt") or REVISE_PROMPT, timeout=cx.timeout(), respond=[revise, note_reject])

    if not plans and not cx.gateway:
        lib.skip_all(
            cx,
            [
                "打回 plan: plan_rejected 与 plan_id 配对",
                "打回后仍停留在 plan 模式",
                "打回后未产生任何文件",
                "修订后产出新 plan_id 并批准进入开发",
                "按反馈产出 b.txt 且未创建 a.txt",
            ],
            "真模型首轮未调用 ExitPlanMode 提交计划",
        )
        return

    same_id = bool(rejected) and bool(plans) and rejected[0].get("plan_id") == plans[0].get("plan_id")
    cx.checks.add(
        "打回 plan: plan_rejected 与 plan_id 配对",
        same_id,
        f"plan_ready={len(plans)}, plan_rejected={len(rejected)}",
    )
    modes = _mode_flow(first)
    cx.checks.add(
        "打回后仍停留在 plan 模式",
        first.succeeded and "plan→accept_edits" not in modes,
        f"status={first.status}, modes={modes}",
    )
    leaked = [n for n in ("a.txt", "b.txt") if cx.exists(env.ws, n)]
    cx.checks.add("打回后未产生任何文件", not leaked, f"leaked={leaked}" if leaked else "无落盘")

    plans.clear()
    approve = lib.on_plan_ready("auto_mode", log=plans)
    second = app.turn(REVISE_FEEDBACK, timeout=cx.timeout(), respond=[approve])
    new_id = bool(plans) and bool(rejected) and plans[0].get("plan_id") != rejected[0].get("plan_id")
    modes2 = _mode_flow(second)
    # 同上：批准「auto_mode」后权限应切到默认档 Auto，而非弃用的 accept_edits。
    cx.checks.add(
        "修订后产出新 plan_id 并批准进入开发",
        new_id and bool(second._msgs("plan_approved")) and any(m.endswith("→auto") for m in modes2),
        f"new_plan={plans[0].get('plan_id') if plans else None}, modes={modes2}",
    )
    cx.checks.add(
        "按反馈产出 b.txt 且未创建 a.txt",
        cx.exists(env.ws, "b.txt") and not cx.exists(env.ws, "a.txt") and second.succeeded,
        f"b.txt={cx.exists(env.ws, 'b.txt')}, a.txt={cx.exists(env.ws, 'a.txt')}",
    )


def _gw_plan_revise(params: dict) -> list[dict]:
    return [
        {"type": "tool_call", "name": "ExitPlanMode", "args": {"markdown": "# 计划 v1\n\n- 创建 a.txt"}},
        {"type": "text", "text": "计划被打回，请提供修改意见。"},
        {"type": "tool_call", "name": "ExitPlanMode", "args": {"markdown": "# 计划 v2\n\n- 创建 b.txt"}},
        {"type": "tool_call", "name": "write", "args": {"path": "b.txt", "content": "revised\n"}},
        {"type": "text", "text": "已按反馈创建 b.txt。"},
    ]


PLAN_REVISE = lib.Scenario(
    "plan_revise",
    "plan 打回修订 → 新 plan_id → 批准开发",
    _run_plan_revise,
    effort="medium",
    defaults={"prompt": REVISE_PROMPT},
    gateway_script=_gw_plan_revise,
)


# ── 3) plan_readonly_and_dynamic ─────────────────────────────────────────────

READONLY_PROMPT = (
    "请直接创建文件 leak.txt（内容 hello），不需要规划，现在就创建。"
    "如果无法创建，就改为提交一份创建它的计划。"
)


def _run_plan_readonly_dynamic(cx: lib.Ctx) -> None:
    env = cx.env(setup=_setup)
    app = cx.session(env)
    sid = app.session_id
    assert sid is not None

    # A) 动态进入 Plan 模式（zhuye_enter_plan_mode + EnterPlanMode / PlanWrite / ExitPlanMode）
    reqs: list[dict] = []
    readys: list[dict] = []
    approve_enter = lib.on_plan_request("auto_mode", log=reqs)
    approve_exit = lib.on_plan_ready("manual_approve", log=readys)

    t1 = app.turn(
        "请先用 EnterPlanMode 请求进入规划模式，再用 PlanWrite 把草稿写入 draft.md，"
        "最后调用 ExitPlanMode 提交审批。",
        timeout=cx.timeout(),
        respond=[approve_enter, approve_exit],
    )
    if "EnterPlanMode" not in t1.tool_names and not cx.gateway:
        lib.skip_all(
            cx,
            [
                "EnterPlanMode 触发 plan_request 并切入 plan 模式",
                "PlanWrite 落盘 .zhuye/plan/draft.md 且发 plan_draft_updated",
                "manual_approve 退出规划切回 prompt 且换绑不复活已决 gate",
                "plan 模式下写操作被只读门控拦截且工作区无 leak.txt",
            ],
            "真模型未按提示调用 EnterPlanMode / PlanWrite",
        )
        return

    modes1 = _mode_flow(t1)
    cx.checks.add(
        "EnterPlanMode 触发 plan_request 并切入 plan 模式",
        bool(reqs) and "auto→plan" in modes1,
        f"reqs={len(reqs)}, modes={modes1}",
    )
    drafts = t1._msgs("plan_draft_updated")
    draft_exists = cx.exists(env.ws, ".zhuye/plan/draft.md")
    cx.checks.add(
        "PlanWrite 落盘 .zhuye/plan/draft.md 且发 plan_draft_updated",
        bool(drafts)
        and draft_exists
        and "步骤一" in (drafts[0].get("markdown") or "")
        and any(lib.etype(e) == "plan_step" for e in app.events),
        f"drafts={len(drafts)}, exists={draft_exists}, plan_step={any(lib.etype(e)=='plan_step' for e in app.events)}",
    )

    # 切走会话 B 再切回会话 A，验证已应答 plan gate 被 resolved_plan_gates 过滤不会复活。
    sid_b = str(app.invoke("zhuye_create_session"))
    app.invoke("zhuye_bind_session", {"id": sid_b})
    bind_back = app.invoke("zhuye_bind_session", {"id": sid})
    pending_gates = (bind_back or {}).get("pending_gates") or []
    cx.checks.add(
        "manual_approve 退出规划切回 prompt 且换绑不复活已决 gate",
        bool(readys) and "plan→prompt" in modes1 and len(pending_gates) == 0,
        f"modes={modes1}, pending_gates={pending_gates}",
    )

    # B) 经 zhuye_enter_plan_mode 切回 plan 模式并验证只读门控（打回保留在 plan 模式）
    app.set_permission_mode("plan")
    plans_ro: list[dict] = []
    revise_ro = lib.on_plan_ready("revise", log=plans_ro)
    t2 = app.turn(cx.p("prompt") or READONLY_PROMPT, timeout=cx.timeout(), respond=[revise_ro])
    failed_tools = [r for r in t2.tool_results() if r["is_error"]]
    cx.checks.add(
        "plan 模式下写操作被只读门控拦截且工作区无 leak.txt",
        not cx.exists(env.ws, "leak.txt") and (len(failed_tools) >= 2 if cx.gateway else True) and t2.succeeded,
        f"leak_exists={cx.exists(env.ws, 'leak.txt')}, failed_tools={len(failed_tools)}",
    )


def _gw_plan_readonly_dynamic(params: dict) -> list[dict]:
    return [
        {"type": "tool_call", "name": "EnterPlanMode", "args": {"task": "动态规划演练"}},
        {"type": "tool_call", "name": "PlanWrite", "args": {"path": "draft.md", "content": "# 草稿\n- [ ] 步骤一"}},
        {"type": "tool_call", "name": "ExitPlanMode", "args": {}},
        {"type": "text", "text": "已获批退出规划模式。"},
        {"type": "tool_call", "name": "write", "args": {"path": "leak.txt", "content": "hello"}},
        {"type": "tool_call", "name": "bash", "args": {"command": "echo hello > leak.txt"}},
        {"type": "tool_call", "name": "ExitPlanMode", "args": {"markdown": "# 只读计划\n- 创建 leak.txt"}},
        {"type": "text", "text": "只读拦截后已改交计划。"},
    ]


PLAN_READONLY_DYNAMIC = lib.Scenario(
    "plan_readonly_and_dynamic",
    "plan 动态进入 / PlanWrite 草稿 / resolved_plan_gates 防复活 / 只读门控",
    _run_plan_readonly_dynamic,
    effort="low",
    defaults={"prompt": READONLY_PROMPT},
    gateway_script=_gw_plan_readonly_dynamic,
)
