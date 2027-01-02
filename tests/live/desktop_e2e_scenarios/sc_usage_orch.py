"""usage 组：子代理取消终态、Autopilot 停用、后台唤醒配置。"""

from __future__ import annotations

import json
import os
import time

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _run_subagent_cancel(cx: lib.DesktopCtx) -> None:
    extra_toml = (
        '[[subagents]]\n'
        'name = "Explorer"\n'
        'role = "explorer"\n'
        'system_prompt = "探索"\n'
        'allowed_tools = ["bash"]\n'
    )

    def router(request: dict, _n: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        tools = [m for m in (request.get("messages") or []) if m.get("role") == "tool"]
        if "SLOW_CANCEL_CHILD" in blob and "CANCEL_PARENT" not in blob:
            if not tools:
                return [_tool("bash", {"command": "sleep 12"})]
            return [_text("慢子代理退出")]
        if "CANCEL_PARENT" in blob and not tools:
            return [_tool("call_explorer", {"prompt": "SLOW_CANCEL_CHILD"})]
        if "AFTER_CANCEL" in blob:
            return [_text("AFTER_CANCEL_OK")]
        return [_text("编排收口。")]

    env = cx.env(extra_toml=extra_toml, router_override=router if cx.gateway else None)
    app = cx.session(env)
    app.set_permission_mode("bypass")
    sub_id = app.submit_user_input("CANCEL_PARENT: 请调用 call_explorer。")
    prog = app.wait(
        lambda e: lib.etype(e) == "subagent_progress"
        and e.get("id") == sub_id
        and (not cx.gateway or lib._msg(e).get("kind") == "tool_begin"),
        timeout=cx.timeout(),
        what="slow child tool_begin",
    )
    child_id = str(lib._msg(prog).get("child_id") or "")
    app.invoke("zhuye_interrupt", {"childId": child_id})
    parent = app.wait_turn_end(sub_id, timeout=cx.timeout(), expected="any")
    status_blob = json.dumps([lib._msg(e) for e in app.events if lib.etype(e) in ("subagent_status", "subagent_progress")], ensure_ascii=False)
    t_after = app.turn("AFTER_CANCEL: 取消后父会话继续。", timeout=cx.timeout())
    cx.checks.add(
        "定向取消后子代理停止且父会话收口并可继续",
        bool(child_id)
        and parent.terminal is not None
        and t_after.completed
        and "AFTER_CANCEL_OK" in (t_after.final_text + t_after.text)
        and ("cancel" in status_blob.lower() or "interrupt" in status_blob.lower() or "abort" in status_blob.lower()),
        f"child_id={child_id}, parent={parent.status}, after={t_after.status}",
    )


USAGE_SUBAGENT_CANCEL = lib.Scenario(
    "usage_subagent_cancel",
    "定向取消运行中子代理后父会话可继续",
    _run_subagent_cancel,
    effort="low",
    gateway_only=True,
)


def _run_autopilot_and_wake(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _n: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        latest = ""
        for msg in request.get("messages") or []:
            if msg.get("role") != "user":
                continue
            text = json.dumps(msg, ensure_ascii=False)
            for mark in ("AUTOPILOT-PATROL-PING", "BG_WAKE_ON", "BG_WAKE_FAIL"):
                if mark in text:
                    latest = mark
        if latest == "AUTOPILOT-PATROL-PING":
            return [_text("AUTOPILOT_FIRE_OK")]
        if latest == "BG_WAKE_ON":
            tools_after = 0
            seen = False
            for msg in request.get("messages") or []:
                text = json.dumps(msg, ensure_ascii=False)
                if msg.get("role") == "user" and "BG_WAKE_ON" in text:
                    seen = True
                    tools_after = 0
                elif seen and msg.get("role") == "tool":
                    tools_after += 1
            if tools_after == 0:
                return [_tool("bash", {"command": "sleep 0.3 && echo BG_WAKE_DONE", "run_in_background": True})]
            return [_text("后台已启动，等待唤醒。")]
        if "唤醒" in blob or "background" in blob.lower() or "BG_WAKE_DONE" in blob:
            return [_text("BG_WAKE_NEXT_OK")]
        return [_text("调度收口。")]

    env = cx.env(
        env_extra={"ZHUYE_AUTOPILOT_TICK_SECS": "1"},
        router_override=router if cx.gateway else None,
        extra_toml='[plugins.config.background-watch]\nauto_wake_on_finish = true\ninclude_failed = true\n',
    )
    app = cx.session(env, label="ap-wake")
    app.invoke(
        "zhuye_update_autopilot_config",
        {
            "config": {
                "enabled": True,
                "schedule": "* * * * *",
                "taskTemplate": "AUTOPILOT-PATROL-PING: 巡检。",
                "maxConcurrent": 1,
            }
        },
    )
    ap_cfg = os.path.join(env.zhuye_home, "autopilot", "config.json")
    if os.path.isfile(ap_cfg):
        past = time.time() - 180
        os.utime(ap_cfg, (past, past))
    try:
        app.wait(lambda e: lib.etype(e) in ("side_channel_finished", *lib.TURN_TERMINAL), timeout=30.0, what="autopilot fire")
    except lib.WaitTimeout:
        pass
    hist = app.invoke("zhuye_autopilot_history") or []
    app.invoke("zhuye_update_autopilot_config", {"config": {**(app.invoke("zhuye_get_autopilot_config") or {}), "enabled": False}})
    hist_len = len(hist)
    time.sleep(2.5)
    hist_after = app.invoke("zhuye_autopilot_history") or []
    cx.checks.add(
        "停用 Autopilot 后不再追加新的触发记录",
        bool(hist) and len(hist_after) == hist_len,
        f"hist={hist[:1]}, after={len(hist_after)}, before={hist_len}",
    )

    app.set_permission_mode("bypass")
    before = sum(1 for e in app.events if lib.etype(e) == "turn_started")
    t_wake = app.turn("BG_WAKE_ON: 启动后台命令。", timeout=cx.timeout(), thread_settings={"approval_policy": "full_access"})
    woke = False
    deadline = time.monotonic() + 20.0
    while time.monotonic() < deadline:
        started = sum(1 for e in app.events if lib.etype(e) == "turn_started")
        if started > before + 1 or any("BG_WAKE_NEXT_OK" in json.dumps(lib._msg(e), ensure_ascii=False) for e in app.events):
            woke = True
            break
        time.sleep(0.2)
    cx.checks.add(
        "开启完成后唤醒时后台结束会自动开始下一轮",
        t_wake.completed and woke,
        f"status={t_wake.status}, woke={woke}, started={sum(1 for e in app.events if lib.etype(e)=='turn_started')}",
    )

    try:
        app.invoke(
            "zhuye_save_plugin_config",
            {"id": "background-watch", "config": {"auto_wake_on_finish": True, "include_failed": False}},
        )
    except lib.IpcError:
        pass
    before_fail = sum(1 for e in app.events if lib.etype(e) == "turn_started")

    def fail_router(request: dict, _n: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        tools = [m for m in (request.get("messages") or []) if m.get("role") == "tool"]
        seen = False
        tools_after = 0
        for msg in request.get("messages") or []:
            text = json.dumps(msg, ensure_ascii=False)
            if msg.get("role") == "user" and "BG_WAKE_FAIL" in text:
                seen = True
                tools_after = 0
            elif seen and msg.get("role") == "tool":
                tools_after += 1
        if seen and tools_after == 0:
            return [_tool("bash", {"command": "sleep 0.2; exit 7", "run_in_background": True})]
        return [_text("失败唤醒探测收口。")]

    # 同一会话继续：失败任务在 include_failed=false 时不应唤醒。
    env.gateway.router = fail_router if env.gateway is not None and hasattr(env.gateway, "router") else getattr(env.gateway, "router_override", None)
    t_fail = app.turn("BG_WAKE_FAIL: 启动会失败的后台命令。", timeout=cx.timeout(), thread_settings={"approval_policy": "full_access"})
    time.sleep(1.5)
    after_fail = sum(1 for e in app.events if lib.etype(e) == "turn_started")
    fail_task = any(
        lib.etype(e) == "background_task_updated"
        and str(lib._msg(e).get("status") or "") == "failed"
        and lib._msg(e).get("auto_wake") is False
        for e in app.events
    )
    cx.checks.add(
        "失败唤醒配置关闭后失败后台任务不自动开下一轮",
        t_fail.completed and fail_task and after_fail == before_fail + 1,
        f"status={t_fail.status}, fail_task={fail_task}, turns={before_fail}->{after_fail}",
    )


USAGE_AUTOPILOT_WAKE = lib.Scenario(
    "usage_autopilot_and_wake",
    "Autopilot 停用与后台任务唤醒配置",
    _run_autopilot_and_wake,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [USAGE_SUBAGENT_CANCEL, USAGE_AUTOPILOT_WAKE]
