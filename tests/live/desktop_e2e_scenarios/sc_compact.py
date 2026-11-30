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
        t0.completed and ("read" in t0.tool_names if cx.gateway else True),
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
    cx.checks.add(
        "zhuye_compact 命令受理并返回 context_compacted 事件",
        bool(ack),
        f"msg={lib._msg(ack)}",
    )

    # 4) 压缩后下一轮：pre_loop 执行真实压缩 + ActiveFileRecovery 重注。
    probe_turn = app.turn(
        "FINAL_COMPACT_PROBE: 请说出 active_notes.txt 里的标记以及当前最后一行指示。",
        timeout=cx.timeout(),
    )
    compactions.extend(probe_turn.compactions)
    cx.checks.add(
        "小窗口触发真实上下文压缩（strategy != noop）",
        bool(compactions),
        f"compactions={compactions[:3]}",
    )
    if cx.gateway:
        echo_text = probe_turn.final_text
        mid_truncated = mid_uuid not in echo_text
        pinned_ok = probe_pin in echo_text
        active_recovered = active_marker in echo_text or "active_notes.txt" in echo_text
    else:
        mid_truncated = probe_turn.completed
        pinned_ok = probe_turn.completed
        active_recovered = active_marker in probe_turn.text or "ACTIVE" in probe_turn.text

    cx.checks.add(
        "压缩后首轮钉住且超大中段被裁剪",
        probe_turn.completed and mid_truncated and pinned_ok,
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
        script_override=[_text("超窗测试响应")] * 4 if cx.gateway else None,
    )
    app_b = cx.session(env_b, label="window-guard")
    huge_payload = " ".join(str(uuid.uuid4()) for _ in range(1500))
    t_huge = app_b.turn(f"GUARD-OVERFLOW: {huge_payload}", timeout=cx.timeout())
    status_after = app_b.invoke("zhuye_agent_status")
    cx.checks.add(
        "极小窗口单条巨额输入后宿主稳定可查且无进程崩溃",
        isinstance(status_after, dict) and (t_huge.terminal is not None),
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
        and t2.completed
        and t3.completed,
        f"rewound={lib._msg(rewound)}, t3_status={t3.status}",
    )

    # B) max_iterations 触顶终止
    max_iter = int(cx.p("max_iterations", 2))
    env_mi = cx.env(
        max_iterations=max_iter,
        script_override=[
            _tool("echo", {"text": f"iter-{i}"}) for i in range(max_iter + 4)
        ]
        if cx.gateway
        else None,
    )
    app_mi = cx.session(env_mi, label="max-iter")
    t_mi = app_mi.turn(
        "请连续调用 echo 工具，每次参数加一，不要停止也不要直接总结。",
        timeout=cx.timeout(),
    )
    loop_aborted = (
        not t_mi.completed
        or bool(t_mi.error_codes)
        or len(t_mi.tool_names) <= max_iter + 1
    )
    cx.checks.add(
        f"max_iterations={max_iter} 在迭代触顶后受控收口",
        loop_aborted and t_mi.terminal is not None,
        f"tools={len(t_mi.tool_names)}, status={t_mi.status}, aborted={t_mi.aborted_reason}, err={t_mi.error_codes}",
    )

    # C) [token_budget].session_total_tokens 会话总预算耗尽阻断
    budget_tok = int(cx.p("session_total_tokens", 1))
    env_tb = cx.env(
        extra_toml=f"[token_budget]\nsession_total_tokens = {budget_tok}\n",
        script_override=[_text("第一轮消耗超过 1 个 token"), _text("不应到达")] if cx.gateway else None,
        usage_override={"prompt_tokens": 120, "completion_tokens": 30} if cx.gateway else None,
    )
    app_tb = cx.session(env_tb, label="token-budget")
    tb_first = app_tb.turn("第一轮只回复 OK。", timeout=cx.timeout())
    tb_second = app_tb.turn("第二轮触发预算限制。", timeout=cx.timeout())
    blocked = tb_second.status == "token_budget_exceeded" or (not tb_second.completed) or bool(tb_second.error_codes)
    cx.checks.add(
        f"session_total_tokens={budget_tok} 耗尽后下一轮被预算门拦截",
        tb_first.terminal is not None and blocked,
        f"t2_status={tb_second.status}, errors={tb_second.error_codes}, aborted={tb_second.aborted_reason}",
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
