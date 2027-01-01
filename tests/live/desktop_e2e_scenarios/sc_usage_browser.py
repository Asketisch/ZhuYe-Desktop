"""usage 组：浏览器工具成功/失败，以及扩展失败与协议观测事件。"""

from __future__ import annotations

import json
import os
import stat
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import desktop_e2e_lib as lib
from desktop_e2e_scenarios.sc_ext import _INLINE_MCP_PY


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


class _Page(BaseHTTPRequestHandler):
    def do_GET(self) -> None:  # noqa: N802
        body = b"<html><body><h1>BROWSER_PAGE_OK</h1></body></html>"
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_args) -> None:
        return


def _run_browser_tools(cx: lib.DesktopCtx) -> None:
    srv = ThreadingHTTPServer(("127.0.0.1", 0), _Page)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    url = f"http://127.0.0.1:{srv.server_port}/"

    def router(request: dict, _n: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        tools = [m for m in (request.get("messages") or []) if m.get("role") == "tool"]
        n = len(tools)
        def tools_after(mark: str) -> int:
            seen = False
            count = 0
            for msg in request.get("messages") or []:
                text = json.dumps(msg, ensure_ascii=False)
                if msg.get("role") == "user" and mark in text:
                    seen = True
                    count = 0
                elif seen and msg.get("role") == "tool":
                    count += 1
            return count if seen else -1

        if tools_after("BROWSER_OK") >= 0:
            seq = [
                _tool("browser_navigate", {"action": "goto", "url": url}),
                _tool("browser_snapshot", {}),
            ]
            n_ok = tools_after("BROWSER_OK")
            return [seq[n_ok]] if n_ok < len(seq) else [_text("浏览器读取完成。")]
        if tools_after("BROWSER_FAIL") == 0:
            return [_tool("browser_navigate", {"action": "goto", "url": url})]
        return [_text("浏览器失败路径收口。")]

    try:
        # 场景 TMPDIR 路径过长时 Chrome 单例套接字会直接中止。
        short_tmp = "/tmp/zhuye-browser-e2e"
        os.makedirs(short_tmp, exist_ok=True)
        chrome = "/usr/bin/google-chrome-stable" if os.path.isfile("/usr/bin/google-chrome-stable") else ""
        env_extra = {"TMPDIR": short_tmp}
        if chrome:
            env_extra["ZHUYE_BROWSER_EXECUTABLE"] = chrome
        env = cx.env(router_override=router if cx.gateway else None, env_extra=env_extra)
        app = cx.session(env, label="browser-ok")
        app.set_permission_mode("bypass")
        t_ok = app.turn(
            "BROWSER_OK: 打开本地页并读取。",
            timeout=cx.timeout(),
            thread_settings={"approval_policy": "full_access"},
        )
        nav = " ".join(c.get("text") or "" for c in lib.tool_calls_by_name(t_ok, "browser_navigate"))
        snap = " ".join(c.get("text") or "" for c in lib.tool_calls_by_name(t_ok, "browser_snapshot"))
        cx.checks.add(
            "浏览器打开本地页并读到页面正文",
            t_ok.completed
            and "browser_navigate" in t_ok.tool_names
            and ("BROWSER_PAGE_OK" in (nav + snap) or "BROWSER_PAGE_OK" in t_ok.text),
            f"status={t_ok.status}, nav={nav[:160]!r}, snap={snap[:160]!r}",
        )
        app.close()

        env_fail = cx.env(
            env_extra={"ZHUYE_BROWSER_EXECUTABLE": "/no/such/zhuye-chrome"},
            router_override=router if cx.gateway else None,
        )
        app_fail = cx.session(env_fail, label="browser-fail")
        app_fail.set_permission_mode("bypass")
        t_fail = app_fail.turn(
            "BROWSER_FAIL: 在缺少运行时时打开页面。",
            timeout=cx.timeout(),
            thread_settings={"approval_policy": "full_access"},
        )
        fail_calls = lib.tool_calls_by_name(t_fail, "browser_navigate")
        fail_text = " ".join(c.get("text") or "" for c in fail_calls)
        failed = any(c.get("is_error") for c in fail_calls) or any(
            tok in fail_text.lower() for tok in ("not found", "unavailable", "未找到", "失败", "no such", "executable")
        )
        cx.checks.add(
            "浏览器运行时不可用时工具给出明确失败",
            t_fail.terminal is not None and failed,
            f"status={t_fail.status}, fail={fail_text[:200]!r}, tools={t_fail.tool_names}",
        )
    finally:
        srv.shutdown()
        th.join(timeout=5)
        srv.server_close()


USAGE_BROWSER_TOOLS = lib.Scenario(
    "usage_browser_tools",
    "浏览器工具成功读取页面，以及运行时不可用失败",
    _run_browser_tools,
    effort="low",
    gateway_only=True,
)


def _run_ext_failures(cx: lib.DesktopCtx) -> None:
    mcp_py = os.path.join(cx.work, "usage_mcp_dyn.py")
    with open(mcp_py, "w", encoding="utf-8") as f:
        f.write(_INLINE_MCP_PY)
    os.chmod(mcp_py, os.stat(mcp_py).st_mode | stat.S_IXUSR)

    def router(request: dict, _n: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        tools_decl = json.dumps(request.get("tools") or [], ensure_ascii=False)
        called = [m for m in (request.get("messages") or []) if m.get("role") == "tool"]
        if "MCP_LIST" in blob and "dyn_extra" in tools_decl and not called:
            return [_tool("mcp__dyn__dyn_extra", {})]
        if "MCP_LIST" in blob:
            return [_text("动态工具清单已进入请求。")]
        return [_text("扩展失败路径收口。")]

    env = cx.env(
        extra_toml=(
            "[plugins.config.background-watch]\n"
            "auto_wake_on_finish = false\n"
            "include_failed = false\n"
            "\n"
            "[lsp_servers.broken]\n"
            'command = "/no/such/zhuye-lsp"\n'
            'file_patterns = [{ glob = "**/*.rs", language_id = "rust" }]\n'
        ),
        router_override=router if cx.gateway else None,
        env_extra={"DESK_MCP_MODE": "dynamic"},
    )
    app = cx.session(env)

    # 内置插件配置：关闭完成后自动唤醒。
    try:
        app.invoke(
            "zhuye_save_plugin_config",
            {"id": "background-watch", "config": {"auto_wake_on_finish": False, "include_failed": False}},
        )
    except lib.IpcError:
        pass
    app.set_permission_mode("bypass")
    before_turns = sum(1 for e in app.events if lib.etype(e) == "turn_started")
    t_bg = app.turn(
        "请用 bash 后台执行 sleep 0.4 && echo BG_WAKE_MARK",
        timeout=cx.timeout(),
        thread_settings={"approval_policy": "full_access"},
    )
    # 给自动唤醒一个观察窗口；关闭后不应再开新回合。
    import time

    time.sleep(1.2)
    after_turns = sum(1 for e in app.events if lib.etype(e) == "turn_started")
    cx.checks.add(
        "内置插件关闭自动唤醒后后台完成不再开新回合",
        t_bg.completed and after_turns == before_turns + 1,
        f"status={t_bg.status}, turns={before_turns}->{after_turns}",
    )

    app.invoke(
        "zhuye_upsert_mcp_server",
        {"name": "dyn", "entry": {"type": "stdio", "command": sys.executable, "args": [mcp_py], "env": {"DESK_MCP_MODE": "dynamic"}}},
    )
    try:
        app.wait_or_seen(lambda e: lib.etype(e) == "mcp_server_started", timeout=20.0, what="dyn mcp started")
    except lib.WaitTimeout:
        pass
    t_mcp = app.turn("MCP_LIST: 使用动态工具。", timeout=cx.timeout(), respond=[lib.on_approval("approve")])
    reqs = getattr(env.gateway, "requests", []) or []
    last_tools = json.dumps((reqs[-1] if reqs else {}).get("tools") or [], ensure_ascii=False)
    dyn_calls = lib.tool_calls_by_name(t_mcp, "mcp__dyn__dyn_extra")
    cx.checks.add(
        "MCP 工具清单变化后下一轮请求使用新工具",
        t_mcp.completed and ("dyn_extra" in last_tools or bool(dyn_calls)),
        f"status={t_mcp.status}, tools_has_dyn={'dyn_extra' in last_tools}, calls={len(dyn_calls)}",
    )

    app.invoke(
        "zhuye_upsert_mcp_server",
        {"name": "broken", "entry": {"type": "stdio", "command": "/no/such/zhuye-mcp", "args": []}},
    )
    failed_evt = None
    try:
        failed_evt = app.wait_or_seen(
            lambda e: lib.etype(e) == "mcp_server_failed",
            timeout=15.0,
            what="mcp_server_failed",
        )
    except lib.WaitTimeout:
        failed_evt = None
    t_alive = app.turn("MCP_FAIL_ALIVE: 主会话仍可对话。", timeout=cx.timeout())
    fail_blob = json.dumps(lib._msg(failed_evt) if failed_evt else {}, ensure_ascii=False)
    cx.checks.add(
        "MCP 启动失败发出失败状态且主会话仍可完成回合",
        t_alive.completed and failed_evt is not None,
        f"failed={fail_blob[:160]!r}, status={t_alive.status}",
    )

    app.invoke("zhuye_lsp_set_enabled", {"enabled": True})
    probe = os.path.join(env.ws, "lsp-fail.rs")
    with open(probe, "w", encoding="utf-8") as f:
        f.write("fn main() {}\n")
    try:
        app.invoke("zhuye_lsp_warmup", {"path": probe})
    except lib.IpcError:
        pass
    lsp_failed = None
    try:
        lsp_failed = app.wait_or_seen(lambda e: lib.etype(e) == "lsp_server_failed", timeout=12.0, what="lsp_server_failed")
    except lib.WaitTimeout:
        lsp_failed = None
    lsp_status = app.invoke("zhuye_lsp_status") or {}
    lsp_blob = json.dumps({"evt": lib._msg(lsp_failed) if lsp_failed else {}, "st": lsp_status}, ensure_ascii=False)
    cx.checks.add(
        "LSP 启动失败记录失败原因且宿主仍可查询",
        lsp_failed is not None
        and "lsp spawn failed" in lsp_blob
        and isinstance(lsp_status, dict)
        and "diagnostics" in lsp_status,
        f"lsp={lsp_blob[:240]!r}",
    )

    qid = str(app.invoke("zhuye_query_plugins"))
    plugin_state = None
    try:
        plugin_state = app.wait(lambda e: e.get("id") == qid and lib.etype(e) == "plugin_state", 15.0, what="plugin_state")
    except lib.WaitTimeout:
        plugin_state = None
    bundled = app.invoke("zhuye_list_bundled_plugins") or []
    state_blob = json.dumps(lib._msg(plugin_state) if plugin_state else {}, ensure_ascii=False)
    cx.checks.add(
        "query_plugins 后插件状态可被行为核对",
        plugin_state is not None
        and lib.etype(plugin_state) == "plugin_state"
        and "goal-mode" in state_blob
        and any("goal-mode" in json.dumps(item) for item in bundled),
        f"qid={qid}, bundled={len(bundled)}, state_has_goal={'goal-mode' in state_blob}",
    )


USAGE_EXT_FAILURES = lib.Scenario(
    "usage_ext_failures",
    "插件配置、MCP 清单变化与启动失败、LSP 失败",
    _run_ext_failures,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [USAGE_BROWSER_TOOLS, USAGE_EXT_FAILURES]
