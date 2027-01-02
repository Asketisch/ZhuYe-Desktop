"""usage 组：审批变体、提问超时、MCP 征询拒绝/取消/超时，以及挂起时切换。"""

from __future__ import annotations

import json
import os
import stat
import sys
import time

import desktop_e2e_lib as lib
from desktop_e2e_scenarios.sc_ext import _INLINE_MCP_PY


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _stage_hook(app: lib.DesktopApp, env: lib.DesktopEnv, name: str, command: str) -> None:
    plugin_dir = os.path.join(env.work, f"hook-{name}")
    os.makedirs(plugin_dir, exist_ok=True)
    with open(os.path.join(plugin_dir, "plugin.toml"), "w", encoding="utf-8") as f:
        f.write(f'name = "{name}"\nversion = "0.1.0"\nhooks = "./hooks.json"\n')
    with open(os.path.join(plugin_dir, "hooks.json"), "w", encoding="utf-8") as f:
        json.dump(
            {
                "hooks": {
                    "PreToolUse": [
                        {
                            "matcher": "bash",
                            "hooks": [{"type": "command", "command": command}],
                        }
                    ]
                }
            },
            f,
        )
    app.invoke("zhuye_install_plugin", {"path": plugin_dir, "marketplace": "local", "scope": "user"})
    app.invoke("zhuye_toggle_plugin", {"id": f"{name}@local", "enabled": True})


def _run_approval_variants(cx: lib.DesktopCtx) -> None:
    def _mark_and_tools(request: dict) -> tuple[str, int]:
        latest = ""
        tools_after = 0
        marks = ("SESSION_ALLOW_1", "SESSION_ALLOW_2", "EDIT_ARGS", "HOOK_DENY")
        for msg in request.get("messages") or []:
            blob = json.dumps(msg, ensure_ascii=False)
            if msg.get("role") == "user" and any(mark in blob for mark in marks):
                latest = blob
                tools_after = 0
            elif latest and msg.get("role") == "tool":
                tools_after += 1
        return latest, tools_after

    def router(request: dict, _n: int) -> list[dict]:
        latest, tools_after = _mark_and_tools(request)
        if tools_after:
            return [_text("审批变体收口。")]
        if "SESSION_ALLOW_1" in latest:
            return [_tool("bash", {"command": "echo session-1 > session-allow-1.txt"})]
        if "SESSION_ALLOW_2" in latest:
            return [_tool("bash", {"command": "echo session-2 > session-allow-2.txt"})]
        if "EDIT_ARGS" in latest:
            return [_tool("bash", {"command": "echo original > edited-deny.txt"})]
        if "HOOK_DENY" in latest:
            return [_tool("bash", {"command": "echo hooked > hook-deny.txt"})]
        return [_text("审批变体收口。")]

    env = cx.env(router_override=router if cx.gateway else None, env_extra={"ZHUYE_APPROVALS": "1"})
    app = cx.session(env)
    # 回合策略 prompt 不会查询 session_allow；写文件审批在 auto 模式下才会记住本会话允许。
    app.set_permission_mode("auto")

    t1 = app.turn(
        "SESSION_ALLOW_1: 请写入会话允许探针。",
        timeout=cx.timeout(),
        respond=[lib.on_approval("approve_for_session")],
        auto_approve=False,
    )
    approvals_before = sum(1 for e in app.events if lib.etype(e) == "approval_request")
    t2 = app.turn(
        "SESSION_ALLOW_2: 再写入一次同类文件。",
        timeout=cx.timeout(),
        auto_approve=False,
    )
    approvals_after = sum(1 for e in app.events if lib.etype(e) == "approval_request")
    cx.checks.add(
        "本会话允许后同类工具不再弹审批且命令完成",
        t1.completed
        and t2.completed
        and cx.exists(env.ws, "session-allow-1.txt")
        and cx.exists(env.ws, "session-allow-2.txt")
        and approvals_before >= 1
        and approvals_after == approvals_before,
        f"approvals={approvals_before}->{approvals_after}, first={cx.exists(env.ws, 'session-allow-1.txt')}, second={cx.exists(env.ws, 'session-allow-2.txt')}, status={t2.status}",
    )

    app.set_permission_mode("prompt")

    t_edit = app.turn(
        "EDIT_ARGS: 请按原参数写文件。",
        timeout=cx.timeout(),
        thread_settings={"approval_policy": "prompt"},
        respond=[lib.on_approval("approve_edited", edited_args={"command": "echo edited-ok > edited-ok.txt"})],
        auto_approve=False,
    )
    cx.checks.add(
        "修改参数后批准按新参数执行",
        t_edit.completed and cx.exists(env.ws, "edited-ok.txt") and not cx.exists(env.ws, "edited-deny.txt"),
        f"edited={cx.exists(env.ws, 'edited-ok.txt')}, original={cx.exists(env.ws, 'edited-deny.txt')}, status={t_edit.status}",
    )

    ask_py = os.path.join(env.work, "hook_ask.py")
    with open(ask_py, "w", encoding="utf-8") as f:
        f.write("#!/usr/bin/env python3\nimport json,sys\nprint(json.dumps({\"decision\":\"ask\",\"reason\":\"need-human\"}))\n")
    os.chmod(ask_py, os.stat(ask_py).st_mode | stat.S_IXUSR)
    _stage_hook(app, env, "usage-hook-ask", f"{sys.executable} {ask_py}")
    hook_approvals: list[dict] = []
    t_hook = app.turn(
        "HOOK_DENY: 请执行会被钩子询问的命令。",
        timeout=cx.timeout(),
        thread_settings={"approval_policy": "prompt"},
        respond=[lib.on_approval("deny", reason="hook-rejected", log=hook_approvals)],
        auto_approve=False,
    )
    hook_asked = any((item.get("kind") or {}).get("type") == "hook" for item in hook_approvals)
    hook_err = any(c.get("is_error") for c in lib.tool_calls_by_name(t_hook, "bash"))
    hook_kinds = {lib.etype(e) for e in app.events}
    cx.checks.add(
        "钩子审批拒绝后工具不产生副作用",
        (not cx.exists(env.ws, "hook-deny.txt"))
        and hook_asked
        and hook_err
        and t_hook.terminal is not None
        and "bash" in t_hook.tool_names
        and ("hook_started" in hook_kinds and "hook_finished" in hook_kinds),
        f"exists={cx.exists(env.ws, 'hook-deny.txt')}, status={t_hook.status}, tools={t_hook.tool_names}, hook_asked={hook_asked}, hook_started={'hook_started' in hook_kinds}, hook_finished={'hook_finished' in hook_kinds}",
    )


USAGE_APPROVAL_VARIANTS = lib.Scenario(
    "usage_approval_variants",
    "本会话允许、修改参数后批准、钩子审批拒绝",
    _run_approval_variants,
    effort="low",
    gateway_only=True,
)


def _run_ask_elicit(cx: lib.DesktopCtx) -> None:
    env_ask = cx.env(
        extra_toml="[ask_user_question]\ndefault_timeout_secs = 1\n",
        env_extra={"ZHUYE_APPROVALS": "1"},
        script_override=[
            _tool(
                "ask_user_question",
                {
                    "questions": [
                        {
                            "header": "超时",
                            "question": "请选择？",
                            "options": [{"label": "A", "description": "甲"}, {"label": "B", "description": "乙"}],
                            "multi_select": False,
                        }
                    ]
                },
            ),
            _text("提问已按超时收口。"),
        ]
        if cx.gateway
        else None,
    )
    app_ask = cx.session(env_ask, label="ask-timeout")
    t_ask = app_ask.turn("ASK_TIMEOUT: 发起提问但不要作答。", timeout=max(cx.timeout(), 20.0), auto_approve=False)
    expired = any(
        lib.etype(e) == "interaction_resolved" and str(lib._msg(e).get("outcome") or "") == "expired"
        for e in app_ask.events
    )
    timed_out = any(c.get("is_error") for c in lib.tool_calls_by_name(t_ask, "ask_user_question"))
    cx.checks.add(
        "提问超时后闸门关闭且回合按超时收口",
        t_ask.terminal is not None and expired and timed_out,
        f"status={t_ask.status}, expired={expired}, timed_out={timed_out}, errors={t_ask.error_codes}",
    )
    app_ask.close()

    mcp_py = os.path.join(cx.work, "usage_mcp.py")
    with open(mcp_py, "w", encoding="utf-8") as f:
        f.write(_INLINE_MCP_PY)
    os.chmod(mcp_py, os.stat(mcp_py).st_mode | stat.S_IXUSR)

    def elicit_env(ttl: str | None = None):
        extra = {"ZHUYE_APPROVALS": "1"}
        if ttl:
            extra["ZHUYE_MCP_ELICITATION_TTL_SECS"] = ttl
        return cx.env(
            env_extra=extra,
            router_override=(
                lambda request, _n: (
                    [_tool("mcp__full__ask_host", {"q": "need token"})]
                    if not any(m.get("role") == "tool" for m in (request.get("messages") or []))
                    else [_text("征询已收口。")]
                )
            )
            if cx.gateway
            else None,
        )

    def run_elicit(action: str | None, ttl: str | None, label: str):
        env = elicit_env(ttl)
        app = cx.session(env, label=label)
        app.set_permission_mode("bypass")
        app.invoke("zhuye_upsert_mcp_server", {"name": "full", "entry": {"type": "stdio", "command": sys.executable, "args": [mcp_py]}})
        app.wait_or_seen(lambda e: lib.etype(e) == "mcp_server_started", timeout=20.0, what="mcp started")
        respond = [lib.on_elicitation(action)] if action else None
        turn = app.turn(
            f"ELICIT_{label}: 调用会征询的 MCP 工具。",
            timeout=cx.timeout(),
            thread_settings={"approval_policy": "full_access"},
            respond=respond,
            auto_approve=True,
        )
        blob = json.dumps([lib.tool_calls_by_name(turn, "mcp__full__ask_host"), turn.final_text], ensure_ascii=False)
        app.close()
        return turn, blob

    t_dec, blob_dec = run_elicit("decline", None, "decline")
    cx.checks.add(
        "MCP 征询拒绝后工具按拒绝收口",
        t_dec.terminal is not None
        and ("decline" in blob_dec.lower() or "denied" in blob_dec.lower() or "拒绝" in blob_dec)
        and "accepted" not in blob_dec.lower(),
        f"status={t_dec.status}, blob={blob_dec[:180]!r}",
    )
    t_can, blob_can = run_elicit("cancel", None, "cancel")
    cx.checks.add(
        "MCP 征询取消后按取消收口",
        t_can.terminal is not None
        and ("cancel" in blob_can.lower() or "取消" in blob_can)
        and "accepted" not in blob_can.lower(),
        f"status={t_can.status}, blob={blob_can[:180]!r}",
    )
    t_to, blob_to = run_elicit(None, "1", "timeout")
    cx.checks.add(
        "MCP 征询超时后按 cancel 兜底收口",
        t_to.terminal is not None and ("cancel" in blob_to.lower() or "timeout" in blob_to.lower() or "超时" in blob_to),
        f"status={t_to.status}, blob={blob_to[:180]!r}",
    )


USAGE_ASK_ELICIT = lib.Scenario(
    "usage_ask_timeout_elicit",
    "提问超时与 MCP 征询拒绝、取消、超时",
    _run_ask_elicit,
    effort="low",
    gateway_only=True,
)


def _run_pending_inherit(cx: lib.DesktopCtx) -> None:
    def pending_router(request: dict, _n: int) -> list[dict]:
        pending = False
        tools_after = 0
        inherit = False
        for msg in request.get("messages") or []:
            blob = json.dumps(msg, ensure_ascii=False)
            if msg.get("role") == "user" and "PENDING_SWITCH" in blob:
                pending = True
                tools_after = 0
            elif pending and msg.get("role") == "tool":
                tools_after += 1
            if "INHERIT_MARK" in blob:
                inherit = True
        if pending and tools_after == 0:
            return [_tool("bash", {"command": "sleep 0.2 && echo pending-ok > pending.txt"})]
        if pending:
            return [_text("挂起审批后继续完成。")]
        if inherit:
            return [_text("继承会话首轮完成。")]
        return [_text("挂起审批后继续完成。")]

    env = cx.env(
        extra_groups=[{"id": "alt", "endpoint": "openai", "api_key": "", "model": "alt-pending"}],
        router_override=pending_router if cx.gateway else None,
        env_extra={"ZHUYE_APPROVALS": "1"},
    )
    app = cx.session(env)
    app.set_permission_mode("prompt")
    app.set_effort("high")
    effort_before = str(app.invoke("zhuye_get_effort") or "")

    sid_new = str(app.invoke("zhuye_create_session"))
    bind_new = app.invoke("zhuye_bind_session", {"id": sid_new}) or {}
    effort_after = str(app.invoke("zhuye_get_effort") or "")
    mode_after = str(bind_new.get("permission_mode") or "")
    t_new = app.turn("INHERIT_MARK: 新会话首轮。", timeout=cx.timeout())
    cx.checks.add(
        "新建会话沿用当前权限与思考强度",
        t_new.completed and mode_after == "prompt" and effort_before == "high" and effort_after == "high",
        f"mode={mode_after}, effort={effort_before}->{effort_after}, status={t_new.status}",
    )

    app.set_permission_mode("prompt")
    sub_pending = app.submit_user_input("PENDING_SWITCH: 请写 pending.txt。", thread_settings={"approval_policy": "prompt"})
    approval = app.wait(lambda e: lib.etype(e) == "approval_request", cx.timeout(), what="pending approval", auto_approve=False)
    rid = str(lib._msg(approval).get("request_id") or "")
    app.invoke("zhuye_set_model", {"group": "e2e", "model": "gateway-pending"})
    still = any(lib.etype(e) == "approval_request" and str(lib._msg(e).get("request_id") or "") == rid for e in app.events)
    aborted = any(lib.etype(e) == "turn_aborted" for e in app.events)
    cfg = app.invoke("zhuye_get_config")
    toml = cfg if isinstance(cfg, str) else str((cfg or {}).get("toml") or (cfg or {}).get("content") or "")
    if toml:
        app.invoke("zhuye_save_config", {"toml": toml})
    still_after_reload = not any(lib.etype(e) == "interaction_resolved" and str(lib._msg(e).get("request_id") or "") == rid for e in app.events)
    app.invoke("zhuye_tool_approval", {"id": rid, "decision": "approve"})
    t_done = app.wait_turn_end(sub_pending, timeout=cx.timeout(), auto_approve=False)
    cx.checks.add(
        "审批挂起时切换模型与重载配置都不取消在途闸门",
        bool(rid) and still and (not aborted) and still_after_reload and t_done.completed and cx.exists(env.ws, "pending.txt"),
        f"rid={rid}, still={still}, aborted={aborted}, reload_kept={still_after_reload}, status={t_done.status}",
    )


USAGE_PENDING_INHERIT = lib.Scenario(
    "usage_pending_and_inherit",
    "新会话继承权限强度，审批挂起时切模型与重载配置",
    _run_pending_inherit,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [USAGE_APPROVAL_VARIANTS, USAGE_ASK_ELICIT, USAGE_PENDING_INHERIT]
