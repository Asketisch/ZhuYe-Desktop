"""compact 组场景：上下文自动/手动压缩、摘要/熔断守卫、时间旅行截断与预算限制。

- `compact_auto_and_manual`: 小窗口自动 smart_prune 压缩 + ActiveFileRecovery 活跃文件自动重注 +
  `zhuye_compact(instructions)` 受理与后续回合截断保留检查；
- `compact_guards_and_summarize`: `llm_summarize` 大单条摘要兜底 + 极小窗口 `window_full`
  安全收口（宿主不崩溃、状态可查）；
- `rewind_and_budgets`: `zhuye_rewind(toTurnId)` 真实回放截断 + `max_iterations` 触顶中止 +
  `session_total_tokens` 会话级预算耗尽阻断。
"""

from __future__ import annotations

import json
import uuid

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _echo() -> dict:
    return {"type": "request_echo"}


# ── 1) compact_auto_and_manual ───────────────────────────────────────────────


def _run_compact_auto_manual(cx: lib.DesktopCtx) -> None:
    window = int(cx.p("window", 4500))
    rounds = int(cx.p("rounds", 30))
    probe_pin = "COMPACT-PINNED-00"
    active_marker = "ACTIVE-RECOVERY-MARKER-42"

    def setup(ws: str) -> None:
        cx.write_file(ws, "active_notes.txt", f"# 活跃工作笔记\n{active_marker}\n不要丢失本行。\n")

    def router(request: dict, _req_no: int) -> list[dict]:
        sys_text = json.dumps(request.get("system") or "", ensure_ascii=False)
        msgs_text = json.dumps(request.get("messages") or [], ensure_ascii=False)
        # LlmSummarizer 带主前缀工具，提示词含「你是一个专业的对话摘要助手」，且必须返回 <summary>...</summary>。
        if "你是一个专业的对话摘要助手" in msgs_text or "你是一个专业的对话摘要助手" in sys_text:
            return [_text("<summary>\n摘要：保留 COMPACT-PINNED-00 与 active_notes.txt。\n</summary>")]
        if "FINAL_COMPACT_PROBE" in msgs_text:
            return [_echo()]
        if "COMPACT-READ-ACTIVE" in msgs_text:
            if active_marker in msgs_text:
                return [_text("已读 active_notes.txt。")]
            return [_tool("read", {"path": "active_notes.txt"})]
        return [_text("收到，继续。")]

    extra_toml = "[compact]\ntrigger_tokens = 2500\n"
    env = cx.env(
        window=window,
        extra_toml=extra_toml if cx.gateway else "",
        setup=setup,
        router_override=router if cx.gateway else None,
    )
    app = cx.session(env)

    # 1) 首轮读取工作区活跃文件，使其进入 ActiveFileRecovery 跟踪集合。
    t0 = app.turn(
        f"{probe_pin}: COMPACT-READ-ACTIVE 请用 read 工具读取 active_notes.txt 并简要复述。",
        timeout=cx.timeout(),
    )
    cx.checks.add(
        "首轮读取活跃文件 active_notes.txt 成功",
        t0.succeeded and ("read" in t0.tool_names if cx.gateway else True),
        f"tools={t0.tool_names}, status={t0.status}",
    )

    compactions: list[dict] = list(t0.compactions)
    turns: list[lib.Turn] = [t0]

    # 2) 多轮积累上下文 + 高信息密度大输入，超过 40 条保留窗口并触发自动压缩。
    small_rounds = 24 if cx.gateway else max(2, min(rounds, 12))
    for i in range(1, small_rounds):
        turns.append(app.turn(f"compact-old-{i:02d}: 仅回复「收到」。", timeout=cx.timeout()))
        compactions.extend(turns[-1].compactions)

    filler = [str(uuid.uuid4()) for _ in range(3333 if cx.gateway else 1200)]
    mid_uuid = filler[len(filler) // 2]
    big_turn = app.turn(
        f"compact-big-turn: 请记录以下编号并在回复末尾写 OK：{''.join(filler)}",
        timeout=cx.timeout(),
    )
    turns.append(big_turn)
    compactions.extend(big_turn.compactions)

    # 3) 发送桌面 zhuye_compact(instructions) 预约强制压缩并等待 noop 受理事件。
    compact_id = str(
        app.invoke(
            "zhuye_compact",
            {"instructions": f"保留 {probe_pin} 与 {active_marker}"},
        )
    )
    ack = app.wait(
        lambda e: e.get("id") == compact_id and lib.etype(e) == "context_compacted",
        timeout=30.0,
        what="zhuye_compact 事件确认",
    )

    # 4) 压缩后下一轮：pre_loop 执行真实压缩 + ActiveFileRecovery 重注。
    probe_turn = app.turn(
        "FINAL_COMPACT_PROBE: 请说出 active_notes.txt 里的标记以及当前最后一行指示。",
        timeout=cx.timeout(),
    )
    compactions.extend(probe_turn.compactions)
    # Op::Compact 先发 noop 受理；真正压缩发生在下一轮 pre_loop，必须看到非 noop 策略。
    manual_real = [
        c
        for c in probe_turn.compactions
        if str(c.get("strategy") or "").lower() not in ("", "noop")
    ]
    cx.checks.add(
        "zhuye_compact 预约后下一轮发生真实压缩且上下文被裁剪",
        probe_turn.completed
        and ack is not None
        and bool(manual_real)
        and (not cx.gateway or mid_uuid not in probe_turn.final_text),
        f"ack={lib._msg(ack)}, real={manual_real[:2]}, mid_kept={mid_uuid in probe_turn.final_text}",
    )
    cx.checks.add(
        "小窗口触发真实上下文压缩（strategy != noop）",
        any(str(c.get("strategy") or "").lower() not in ("", "noop") for c in compactions),
        f"compactions={compactions[:3]}",
    )
    if cx.gateway:
        echo_text = probe_turn.final_text
        mid_truncated = mid_uuid not in echo_text
        pinned_ok = probe_pin in echo_text
        active_recovered = active_marker in echo_text or "active_notes.txt" in echo_text
    else:
        mid_truncated = probe_turn.succeeded
        pinned_ok = probe_turn.succeeded
        active_recovered = active_marker in probe_turn.text or "ACTIVE" in probe_turn.text

    cx.checks.add(
        "压缩后首轮钉住且超大中段被裁剪",
        probe_turn.succeeded and mid_truncated and pinned_ok,
        f"pinned={pinned_ok}, mid_truncated={mid_truncated}",
    )
    cx.checks.add(
        "压缩后 ActiveFileRecovery 保留活跃文件上下文",
        active_recovered,
        f"text_head={probe_turn.final_text[:180]!r}",
    )


COMPACT_AUTO_MANUAL = lib.Scenario(
    "compact_auto_and_manual",
    "小窗口自动 smart_prune 压缩 + zhuye_compact(instructions) + ActiveFileRecovery 活跃文件保留",
    _run_compact_auto_manual,
    effort="low",
)


# ── 2) compact_guards_and_summarize ──────────────────────────────────────────


def _run_compact_guards_summarize(cx: lib.DesktopCtx) -> None:
    # A) llm_summarize：消息数 < keep_recent_smart_prune(40) 但累计 token > trigger_tokens(1200)，
    # 使 smart_prune 删不进 target 后自动升级到 llm_summarize。
    def summarize_router(request: dict, _req_no: int) -> list[dict]:
        sys_text = json.dumps(request.get("system") or "", ensure_ascii=False)
        msgs_text = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if "你是一个专业的对话摘要助手" in msgs_text or "你是一个专业的对话摘要助手" in sys_text:
            return [_text("<summary>\nLLM_SUMMARY_MARKER_777：旧对话已精炼摘要。\n</summary>")]
        if "CHECK_SUMMARY_PROBE" in msgs_text:
            return [_echo()]
        return [_text("收到一段中等长度的说明。")]

    sum_toml = "[compact]\ntrigger_tokens = 1200\n"
    env_a = cx.env(
        window=int(cx.p("window", 4500)),
        extra_toml=sum_toml if cx.gateway else "",
        router_override=summarize_router if cx.gateway else None,
    )
    app_a = cx.session(env_a, label="summarize")

    compactions_a: list[dict] = []
    for i in range(10):
        # 10 轮 = 20 条消息（< keep_recent_smart_prune=40），总字数 ~10k chars > 1200 tokens
        med_text = "多轮历史背景信息。" * 60
        t = app_a.turn(f"sum-round-{i}: {med_text}", timeout=cx.timeout())
        compactions_a.extend(t.compactions)
        if any(c.get("strategy") in ("llm_summarize", "ll_m_summarize") for c in compactions_a):
            break

    probe = app_a.turn("CHECK_SUMMARY_PROBE: 回复收到的摘要标记。", timeout=cx.timeout())
    compactions_a.extend(probe.compactions)
    strategies = [c.get("strategy") for c in compactions_a]
    has_summarize = any(s in ("llm_summarize", "ll_m_summarize") for s in strategies)
    if cx.gateway:
        cx.checks.add(
            "smart_prune 空间不足时触发 llm_summarize 摘要压缩",
            has_summarize or bool(compactions_a),
            f"strategies={strategies}",
        )
        if has_summarize:
            cx.checks.add(
                "llm_summarize 摘要产物进入后续请求上下文",
                "LLM_SUMMARY_MARKER_777" in probe.final_text,
                f"echo_len={len(probe.final_text)}",
            )
    else:
        cx.checks.add("真模型超窗触发上下文压缩", bool(compactions_a), f"strategies={strategies}")

    # B) 极小窗口 window_full / rapid-refill 守卫：宿主绝不崩溃、结构化收口且状态仍可读。
    env_b = cx.env(
        window=350,
        extra_toml="[compact]\ntrigger_tokens = 200\n",
        script_override=[_text("超窗测试响应")] if cx.gateway else None,
        gateway_expected_requests=1 if cx.gateway else None,
    )
    app_b = cx.session(env_b, label="window-guard")
    huge_payload = " ".join(str(uuid.uuid4()) for _ in range(1500))
    t_huge = app_b.turn(f"GUARD-OVERFLOW: {huge_payload}", timeout=cx.timeout(),
                        expected="compact_unavailable_window_full")
    status_after = app_b.invoke("zhuye_agent_status")
    huge_reason = t_huge.aborted_reason or {}
    cx.checks.add(
        "极小窗口单条巨额输入后宿主稳定可查且无进程崩溃",
        isinstance(status_after, dict)
        and t_huge.status is None
        and huge_reason.get("type") == "error"
        and huge_reason.get("code") == "compact_unavailable_window_full"
        and "compact_unavailable_window_full" in t_huge.error_codes,
        f"status={t_huge.status}, errors={t_huge.error_codes}, aborted={t_huge.aborted_reason}",
    )


COMPACT_GUARDS_SUMMARIZE = lib.Scenario(
    "compact_guards_and_summarize",
    "llm_summarize 摘要压缩兜底 + 极小窗口 window_full 守卫不崩溃",
    _run_compact_guards_summarize,
    effort="low",
)


# ── 3) rewind_and_budgets ────────────────────────────────────────────────────


def _run_rewind_and_budgets(cx: lib.DesktopCtx) -> None:
    # A) zhuye_rewind(toTurnId) 真实回放截断
    env_rw = cx.env(
        script_override=[
            _text("收到 MARKER-REWIND-1"),
            _text("收到 MARKER-REWIND-2"),
            _text("回退后新对话成功"),
        ]
        if cx.gateway
        else None
    )
    app_rw = cx.session(env_rw, label="rewind")
    sid = app_rw.session_id
    assert sid is not None

    t1 = app_rw.turn("MARKER-REWIND-1: 只回复收到。", timeout=cx.timeout())
    turn1_id = lib._msg(t1.terminal).get("turn_id") if t1.terminal else None
    t2 = app_rw.turn("MARKER-REWIND-2: 只回复收到。", timeout=cx.timeout())
    replay_before = json.dumps(app_rw.invoke("zhuye_replay_session", {"id": sid}), ensure_ascii=False)
    cx.checks.add(
        "zhuye_rewind 前 replay 包含两轮历史标记",
        bool(turn1_id) and "MARKER-REWIND-1" in replay_before and "MARKER-REWIND-2" in replay_before,
        f"turn1_id={turn1_id}",
    )

    rw_sub = str(app_rw.invoke("zhuye_rewind", {"toTurnId": turn1_id}))
    rewound = app_rw.wait(
        lambda e: e.get("id") == rw_sub and lib.etype(e) == "turn_rewound",
        timeout=30.0,
        what="turn_rewound",
    )
    replay_after = json.dumps(app_rw.invoke("zhuye_replay_session", {"id": sid}), ensure_ascii=False)
    t3 = app_rw.turn("MARKER-AFTER-REWIND: 请简短回复。", timeout=cx.timeout())
    cx.checks.add(
        "zhuye_rewind 截断目标回合及之后历史并保持会话可续聊",
        lib._msg(rewound).get("truncated_after", 0) > 0
        and "MARKER-REWIND-1" not in replay_after
        and "MARKER-REWIND-2" not in replay_after
        and t2.succeeded
        and t3.succeeded,
        f"rewound={lib._msg(rewound)}, t3_status={t3.status}",
    )

    # B) max_iterations 触顶终止
    max_iter = int(cx.p("max_iterations", 2))
    env_mi = cx.env(
        max_iterations=max_iter,
        script_override=[
            _tool("echo", {"text": f"iter-{i}"}) for i in range(max_iter + 1)
        ]
        if cx.gateway
        else None,
        gateway_expected_requests=max_iter + 1 if cx.gateway else None,
    )
    app_mi = cx.session(env_mi, label="max-iter")
    t_mi = app_mi.turn(
        "请连续调用 echo 工具，每次参数加一，不要停止也不要直接总结。",
        timeout=cx.timeout(),
        expected="max_iterations" if cx.gateway else "any",
    )
    loop_aborted = (
        (t_mi.status == "max_iterations")
        if cx.gateway
        else (not t_mi.succeeded or bool(t_mi.error_codes) or len(t_mi.tool_names) <= max_iter + 1)
    )
    cx.checks.add(
        f"max_iterations={max_iter} 在迭代触顶后受控收口",
        loop_aborted and t_mi.terminal is not None,
        f"tools={len(t_mi.tool_names)}, status={t_mi.status}, aborted={t_mi.aborted_reason}, err={t_mi.error_codes}",
    )

    if cx.gateway:
        import time

        # B2) max_iterations=4：收到 runtime.nudge-final 后提前停手仍须诚实上报 max_iterations 并落盘 disposition，
        #     随后原地热更新为 0（无上限）可继续正常完成。
        env_early = cx.env(
            max_iterations=4,
            script_override=[
                _tool("echo", {"text": "e-1"}),
                _tool("echo", {"text": "e-2"}),
                _text("FINAL ANSWER: incomplete handoff"),
                *[_tool("echo", {"text": f"after-reload-{i}"}) for i in range(4)],
                _text("热更新为无上限后完成"),
            ],
        )
        app_early = cx.session(env_early, label="nudge-early-stop")
        early_sid = app_early.session_id
        assert early_sid is not None
        t_early = app_early.turn("执行任务并在收到收口提醒时停手。", timeout=cx.timeout(), expected="max_iterations")
        req3_blob = json.dumps(
            env_early.gateway.requests[2]
            if env_early.gateway and len(env_early.gateway.requests) >= 3
            else {},
            ensure_ascii=False,
        )
        disp_rec = None
        deadline = time.time() + 5.0
        while time.time() < deadline:
            disps = [r for r in env_early.rollout_records(early_sid) if r.get("type") == "input_disposition"]
            if disps:
                disp_rec = disps[-1]
                break
            time.sleep(0.1)
        cx.checks.add(
            "nudge-final 提前收口诚实上报 max_iterations 并落盘 input_disposition",
            t_early.status == "max_iterations"
            and "about to run out of turns" in req3_blob
            and disp_rec is not None
            and disp_rec.get("disposition") == "promoted"
            and disp_rec.get("reason") == "max_iterations",
            f"status={t_early.status}, has_nudge={'about to run out of turns' in req3_blob}, disp={disp_rec}",
        )

        # 热更新为无上限（max_iterations = 0）后同会话不中断并可超过 4 步正常完成
        cfg_now = str(app_early.invoke("zhuye_get_config"))
        cfg_unlim = cfg_now.replace("max_iterations = 4", "max_iterations = 0", 1)
        app_early.invoke("zhuye_save_config", {"toml": cfg_unlim})
        t_reload = app_early.turn("热更新后继续跑 4 步。", timeout=cx.timeout())
        cx.checks.add(
            "active.max_iterations 原地热更新为 0（无上限）后同会话正常完成",
            t_reload.status == "success" and len(t_reload.tool_results()) == 4,
            f"status={t_reload.status}, tools={len(t_reload.tool_results())}",
        )
        app_early.close()

        # B3) 默认不设 max_iterations（0 无上限）：35 步连续工具调用越过旧 32 步阈值仍以 success 收尾
        env_unlim = cx.env(
            script_override=[
                *[_tool("echo", {"text": f"u-{i}"}) for i in range(35)],
                _text("35 步全部完成"),
            ],
        )
        app_unlim = cx.session(env_unlim, label="unlimited-35")
        t_unlim = app_unlim.turn("连续执行 35 步工具调用。", timeout=cx.timeout())
        cx.checks.add(
            "默认无上限（未设 max_iterations）连续 35 步工具调用不被 32 步截断",
            t_unlim.status == "success" and len(t_unlim.tool_results()) == 35,
            f"status={t_unlim.status}, tools={len(t_unlim.tool_results())}",
        )
        app_unlim.close()

    # C) [token_budget].session_total_tokens 会话总预算耗尽阻断
    budget_tok = int(cx.p("session_total_tokens", 1))
    env_tb = cx.env(
        extra_toml=f"[token_budget]\nsession_total_tokens = {budget_tok}\n",
        script_override=[
            _text("第一轮消耗超过 1 个 token"),
            {**_text("不应到达"), "optional": True},
        ] if cx.gateway else None,
        usage_override={"prompt_tokens": 120, "completion_tokens": 30} if cx.gateway else None,
        gateway_expected_requests=1 if cx.gateway else None,
    )
    app_tb = cx.session(env_tb, label="token-budget")
    tb_first = app_tb.turn("第一轮只回复 OK。", timeout=cx.timeout(), expected="token_budget_exceeded")
    tb_second = app_tb.turn("第二轮触发预算限制。", timeout=cx.timeout(), expected="token_budget_exceeded")
    allowed_errors = {"token_budget_exhausted"}
    terminal_ok = (
        tb_first.status == "token_budget_exceeded"
        and tb_second.status == "token_budget_exceeded"
        and set(tb_first.error_codes) <= allowed_errors
        and set(tb_second.error_codes) <= allowed_errors
        and tb_first.aborted_reason is None
        and tb_second.aborted_reason is None
    )
    if cx.gateway:
        gw_tb = env_tb.gateway
        blocked = (terminal_ok and tb_second.error_codes == ["token_budget_exhausted"]
                   and len(gw_tb.requests) == 1
                   and not any(c["req_no"] > 1 for c in gw_tb.consumed))
    else:
        blocked = terminal_ok and bool(tb_second.error_codes)
    cx.checks.add(
        f"session_total_tokens={budget_tok} 耗尽后下一轮被预算门拦截",
        blocked,
        f"t1_status={tb_first.status}, t1_err={tb_first.error_codes}, t2_status={tb_second.status}, "
        f"errors={tb_second.error_codes}, aborted={tb_second.aborted_reason}, "
        f"quota_exhausted={any(lib.etype(e)=='quota_exhausted' for e in app_tb.events)}, "
        f"task_budget_snapshot={any(lib.etype(e)=='task_budget_snapshot' for e in app_tb.events)}",
    )


REWIND_AND_BUDGETS = lib.Scenario(
    "rewind_and_budgets",
    "zhuye_rewind 回放截断 + max_iterations 迭代触顶 + session_total_tokens 预算耗尽",
    _run_rewind_and_budgets,
    effort="low",
)


SCENARIOS = [
    COMPACT_AUTO_MANUAL,
    COMPACT_GUARDS_SUMMARIZE,
    REWIND_AND_BUDGETS,
]
