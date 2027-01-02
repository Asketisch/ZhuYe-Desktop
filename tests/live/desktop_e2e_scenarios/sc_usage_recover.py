"""usage 组：思考/首字节断流、重试耗尽，以及观测事件覆盖。"""

from __future__ import annotations

import json
import os

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _run_stream_cuts(cx: lib.DesktopCtx) -> None:
    attempts = {"THINK_CUT": 0, "PREBYTE_CUT": 0}

    def _latest_mark(request: dict) -> str:
        latest = ""
        for msg in request.get("messages") or []:
            if msg.get("role") != "user":
                continue
            blob = json.dumps(msg, ensure_ascii=False)
            for mark in ("THINK_CUT", "PREBYTE_CUT", "RETRY_EXHAUST"):
                if mark in blob:
                    latest = mark
        return latest

    def router(request: dict, _req_no: int) -> list[dict]:
        mark = _latest_mark(request)
        if mark == "THINK_CUT":
            attempts["THINK_CUT"] += 1
            # 第一次思考半截断开，重试后给出完整回复。
            if attempts["THINK_CUT"] <= 1:
                return [{"type": "disconnect", "phase": "thinking", "text": "THINK_PARTIAL_SHOULD_DROP"}]
            return [_text("THINK_RECOVERED_OK")]
        if mark == "PREBYTE_CUT":
            attempts["PREBYTE_CUT"] += 1
            if attempts["PREBYTE_CUT"] <= 1:
                return [{"type": "disconnect", "phase": "before"}]
            return [_text("PREBYTE_RECOVERED_OK")]
        if mark == "RETRY_EXHAUST":
            return [{"type": "retry_exhausted"}]
        return [_text("恢复路径收口。")]

    env = cx.env(router_override=router if cx.gateway else None)
    app = cx.session(env)

    t_think = app.turn("THINK_CUT: 先思考再回答。", timeout=cx.timeout())
    think_blob = t_think.text + "".join(m.get("delta") or "" for m in t_think._msgs("thinking_delta"))
    recovered = [lib.etype(e) for e in t_think.events if str(lib.etype(e)).startswith("stream_recovery")]
    recovery_needed = [
        "stream_recovery_started",
        "stream_recovery_anchor_selected",
        "stream_recovery_tail_discarded",
        "stream_recovery_retry_started",
    ]
    missing_recovery = [name for name in recovery_needed if name not in recovered and name not in {lib.etype(e) for e in app.events}]
    cx.checks.add(
        "思考流中途断开后半成品被丢弃并恢复",
        t_think.completed
        and "THINK_RECOVERED_OK" in (t_think.final_text + t_think.text)
        and "THINK_PARTIAL_SHOULD_DROP" not in t_think.final_text
        and not missing_recovery
        and any(lib.etype(e) == "thinking_delta" for e in app.events),
        f"status={t_think.status}, text={t_think.final_text!r}, recovery={recovered}, missing={missing_recovery}, think={think_blob[:80]!r}",
    )

    t_pre = app.turn("PREBYTE_CUT: 首字节前断开。", timeout=cx.timeout())
    cx.checks.add(
        "首字节前断开后重试成功或明确失败",
        t_pre.completed and "PREBYTE_RECOVERED_OK" in (t_pre.final_text + t_pre.text),
        f"status={t_pre.status}, text={t_pre.final_text!r}, errors={t_pre.error_codes}",
    )

    t_ex = app.turn("RETRY_EXHAUST: 持续断连。", timeout=cx.timeout(), expected="aborted")
    cx.checks.add(
        "重试耗尽后回合以失败终态收口",
        t_ex.terminal is not None and (not t_ex.completed) and (bool(t_ex.error_codes) or t_ex.aborted_reason is not None or lib.etype(t_ex.terminal) == "turn_aborted"),
        f"status={t_ex.status}, terminal={lib.etype(t_ex.terminal) if t_ex.terminal else None}, errors={t_ex.error_codes}",
    )


USAGE_STREAM_CUTS = lib.Scenario(
    "usage_stream_recovery_cuts",
    "思考断流、首字节前断流与重试耗尽",
    _run_stream_cuts,
    effort="low",
    gateway_only=True,
)


def _run_observe_events(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _n: int) -> list[dict]:
        seen = False
        tools_after = 0
        hang = False
        for msg in request.get("messages") or []:
            blob = json.dumps(msg, ensure_ascii=False)
            if msg.get("role") == "user" and "OBS_TURN" in blob:
                seen = True
                tools_after = 0
                hang = False
            elif seen and msg.get("role") == "tool":
                tools_after += 1
            if msg.get("role") == "user" and "OBS_STEER_BASE" in blob:
                hang = True
        if seen and tools_after == 0:
            return [_tool("bash", {"command": "echo OBS_TOOL_OUT && echo changed > obs-change.txt"})]
        if hang:
            return [
                {
                    "type": "hang",
                    "prefix": {"type": "text", "text": "OBS_STEER_PREFIX"},
                    "reply": {"type": "text", "text": "OBS_STEER_DONE"},
                    "hang_timeout": 30,
                }
            ]
        return [_text("观测回合完成。")]

    env = cx.env(
        router_override=router if cx.gateway else None,
        extra_toml="[task_budget]\ntotal_tokens = 100000\n",
    )
    subprocess = __import__("subprocess")
    subprocess.run(["git", "init", "-q"], cwd=env.ws, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with open(os.path.join(env.ws, "seed.txt"), "w", encoding="utf-8") as f:
        f.write("seed\n")
    subprocess.run(["git", "add", "."], cwd=env.ws, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(
        ["git", "-c", "user.email=e2e@zhuye.local", "-c", "user.name=E2E", "commit", "-qm", "init"],
        cwd=env.ws,
        check=False,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    app = cx.session(env)
    configured = False
    app.set_permission_mode("bypass")
    t1 = app.turn("OBS_TURN: 执行命令并改文件。", timeout=cx.timeout(), thread_settings={"approval_policy": "full_access"})
    # 桌面改名走会话服务；标题事件由 RenameSession Op 广播。
    app.invoke(
        "zhuye_submit",
        {"submission": {"id": "obs-rename", "op": {"type": "rename_session", "title": "obs-renamed"}}},
    )
    try:
        app.wait(lambda e: lib.etype(e) == "session_title_updated", 8.0, what="session_title_updated")
    except lib.WaitTimeout:
        pass
    cfg = app.invoke("zhuye_get_config")
    toml = cfg if isinstance(cfg, str) else str((cfg or {}).get("toml") or "")
    if toml:
        if "max_iterations" in toml:
            toml = toml.replace("max_iterations = 77", "max_iterations = 78")
            if "max_iterations = 78" not in toml:
                import re
                toml = re.sub(r"max_iterations\s*=\s*\d+", "max_iterations = 78", toml, count=1)
        else:
            toml = toml.replace("[active]\n", "[active]\nmax_iterations = 78\n", 1)
        app.invoke("zhuye_save_config", {"toml": toml})
    try:
        app.wait_or_seen(lambda e: lib.etype(e) == "config_reloaded", timeout=8.0, what="config_reloaded")
    except lib.WaitTimeout:
        pass
    try:
        app.wait_or_seen(lambda e: lib.etype(e) == "workspace_changes", timeout=8.0, what="workspace_changes")
    except lib.WaitTimeout:
        pass
    kinds = {lib.etype(e) for e in app.events}
    needed = [
        "session_configured",
        "workspace_changes",
        "context_composition",
        "session_title_updated",
        "config_reloaded",
        "tool_call_output_delta",
    ]
    missing = [name for name in needed if name not in kinds]
    configured = "session_configured" in kinds
    changed = os.path.isfile(os.path.join(env.ws, "obs-change.txt"))
    cx.checks.add(
        "真实回合发出会话配置、变更、上下文构成、标题与配置重载事件",
        t1.completed
        and configured
        and changed
        and not missing
        and "plugins_configured" in kinds
        and "task_budget_snapshot" in kinds,
        f"status={t1.status}, configured={configured}, changed={changed}, missing={missing}",
    )

    gw = env.gateway
    if gw is not None:
        gw.arm_hang()
    sub_base = app.submit_user_input("OBS_STEER_BASE: 保持。")
    if gw is not None:
        gw.wait_until_hanging(timeout=20.0)
    app.invoke("zhuye_steer", {"items": [{"type": "text", "text": "OBS_STEER_MARK"}], "priority": "now"})
    if gw is not None:
        gw.release()
    try:
        app.wait_turn_end(sub_base, timeout=cx.timeout(), expected="any")
    except lib.WaitTimeout:
        pass
    steer_kinds = {lib.etype(e) for e in app.events}
    cx.checks.add(
        "转向提交后出现 steer_queued 或会话仍保持可完成状态",
        "steer_queued" in steer_kinds and "steer_drained" in steer_kinds,
        f"steer_queued={'steer_queued' in steer_kinds}, drained={'steer_drained' in steer_kinds}, status={t1.status}",
    )

    sc = app.invoke(
        "zhuye_start_side_channel",
        {"agentName": "default", "prompt": "SIDE_USAGE: 请回答旁路探针"},
    )
    fast_id = str((sc or {}).get("id") or "")
    try:
        app.wait(
            lambda e: lib.etype(e) == "side_channel_finished" and lib._msg(e).get("id") == fast_id,
            timeout=cx.timeout(),
            what="side_channel_finished",
        )
    except lib.WaitTimeout:
        pass
    # QuerySideChannels 才会发出 side_channel_status 快照。
    app.invoke("zhuye_list_side_channels")
    try:
        app.wait_or_seen(lambda e: lib.etype(e) == "side_channel_status", timeout=8.0, what="side_channel_status")
    except lib.WaitTimeout:
        pass
    kinds_after = {lib.etype(e) for e in app.events}
    app.invoke("zhuye_query_plugins")
    try:
        app.wait_or_seen(lambda e: lib.etype(e) == "plugin_state", timeout=8.0, what="plugin_state")
    except lib.WaitTimeout:
        pass
    app.invoke(
        "zhuye_submit",
        {"submission": {"id": "obs-pending", "op": {"type": "query_pending_interactions"}}},
    )
    try:
        app.wait(lambda e: lib.etype(e) == "pending_interactions", 8.0, what="pending_interactions")
    except lib.WaitTimeout:
        pass
    kinds_after = {lib.etype(e) for e in app.events}
    cx.checks.add(
        "旁路启动后出现 side_channel_started/status 且主会话仍可完成回合",
        bool(fast_id)
        and "side_channel_started" in kinds_after
        and "side_channel_status" in kinds_after
        and "side_channel_finished" in kinds_after
        and t1.completed,
        f"fast_id={fast_id}, kinds={sorted(k for k in kinds_after if 'side_channel' in k)}, status={t1.status}",
    )
    cx.checks.add(
        "查询插件与挂起交互后插件状态和 pending_interactions 可核对",
        "plugin_state" in kinds_after and "pending_interactions" in kinds_after and t1.completed,
        f"plugin_state={'plugin_state' in kinds_after}, pending={'pending_interactions' in kinds_after}, status={t1.status}",
    )


USAGE_OBSERVE_EVENTS = lib.Scenario(
    "usage_observe_events",
    "观测真实回合中的配置、变更、构成与标题事件",
    _run_observe_events,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [USAGE_STREAM_CUTS, USAGE_OBSERVE_EVENTS]
