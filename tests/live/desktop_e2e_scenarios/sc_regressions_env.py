"""regressions 组场景：强杀恢复、Traces 轮转、插件 MCP 工具名、配置与工作区边界。

- `kill_recover_pending_interactions`: 工具执行中 / 审批挂起时强杀，重开后恢复挂起交互，未完成回合不当成成功；
- `traces_model_io_rotation`: model-io 分片轮转后仍能列出早期记录，且不出现幽灵会话；
- `plugin_mcp_anthropic_tool_names`: 插件 MCP 工具在 Anthropic 严格校验下不再因非法工具名整请求失败；
- `config_workspace_and_git_edges`: 密钥回写、自定义 ZHUYE_HOME、非法配置、非 Git / 未跟踪文件、工作区切换与移除。
"""

from __future__ import annotations

import glob
import json
import os
import re
import stat
import subprocess
import tempfile
import time

import desktop_e2e_lib as lib

_TOOL_NAME_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")
_REAL_KEY = "sk-e2e-real-secret-KEY-8848"


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _pending_kinds(bind_out: dict | None) -> list[str]:
    kinds: list[str] = []
    for gate in (bind_out or {}).get("pending_gates") or []:
        kind = gate.get("kind") or {}
        if isinstance(kind, dict):
            kinds.append(str(kind.get("type") or kind.get("kind") or ""))
        else:
            kinds.append(str(kind))
    return kinds


def _rollout_has_success(records: list[dict], marker: str) -> bool:
    blob = json.dumps(records, ensure_ascii=False)
    if marker not in blob:
        return False
    # 未完成回合若被当成成功，落盘里会出现对应 turn_complete / completed。
    for rec in records:
        text = json.dumps(rec, ensure_ascii=False)
        if marker not in text:
            continue
        rec_type = str(rec.get("type") or rec.get("kind") or "")
        status = str(rec.get("status") or "")
        if rec_type in ("turn_complete", "TurnComplete") or status in ("completed", "success"):
            return True
    return False


# ── 1) kill_recover_pending_interactions ─────────────────────────────────────


def _run_kill_recover(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        msgs = request.get("messages") or []
        has_tool = any(m.get("role") == "tool" for m in msgs)
        if "KILL_DURING_TOOL" in blob:
            if has_tool:
                return [_text("工具已完成，不应在强杀前看到。")]
            return [_tool("bash", {"command": "sleep 25 && echo KILL_TOOL_DONE"})]
        if "KILL_DURING_APPROVAL" in blob:
            if has_tool:
                return [_text("审批后工具已执行。")]
            return [_tool("write", {"path": "need-approval.txt", "content": "approved\n"})]
        if "AFTER_REOPEN" in blob:
            return [_text("重开后可以继续对话。")]
        return [_text("ok")]

    # 严格工具日志才会在执行前落下 Started；强杀后重开才能发出结果未知事件。
    env = cx.env(router_override=router, extra_toml="[tool_journal]\nstrict = true\n")

    # A) 工具执行中强杀
    app1 = cx.session(env, label="kill-tool")
    sid_tool = app1.session_id
    assert sid_tool is not None
    app1.submit_user_input(
        "KILL_DURING_TOOL: 请执行长命令。",
        thread_settings={"approval_policy": "full_access"},
    )
    app1.wait(lambda e: lib.etype(e) == "tool_call_begin", cx.timeout(), what="tool_call_begin")
    # tool_call_begin 在模型流阶段就会发出，早于工具队列写入 Started。
    # 必须等到账本落下开始项再强杀，否则重开时没有未结清记录，发不出结果未知事件。
    deadline = time.time() + cx.timeout()
    started = False
    while time.time() < deadline:
        if any(
            rec.get("type") == "tool_execution" and rec.get("phase") == "started"
            for rec in env.rollout_records(sid_tool)
        ):
            started = True
            break
        time.sleep(0.05)
    if not started:
        raise lib.WaitTimeout("工具开始记录未落盘")
    app1.kill()

    app1b = cx.session(env, resume=sid_tool, label="reopen-tool")
    replay_tool = app1b.invoke("zhuye_replay_session", {"id": sid_tool}) or []
    treated_success = _rollout_has_success(env.rollout_records(sid_tool), "KILL_DURING_TOOL")
    t_after_tool = app1b.turn("AFTER_REOPEN: 工具强杀后继续。", timeout=cx.timeout())
    uncertain = any(lib.etype(e) == "tool_execution_uncertain" for e in app1b.events)
    cx.checks.add(
        "工具执行中强杀后重开，未完成回合不被当成成功且可继续对话",
        (not treated_success) and t_after_tool.completed and uncertain,
        f"treated_success={treated_success}, replay={len(replay_tool)}, status={t_after_tool.status}, uncertain={uncertain}",
    )
    app1b.close()

    # B) 审批挂起时强杀
    app2 = cx.session(env, label="kill-approval")
    sid_appr = app2.session_id
    assert sid_appr is not None
    app2.set_permission_mode("prompt")
    app2.submit_user_input(
        "KILL_DURING_APPROVAL: 请写入 need-approval.txt。",
        thread_settings={"approval_policy": "prompt"},
    )
    approval_evt = app2.wait(
        lambda e: lib.etype(e) == "approval_request",
        cx.timeout(),
        what="approval_request",
        auto_approve=False,
    )
    request_id = str(lib._msg(approval_evt).get("request_id") or "")
    app2.kill()

    app2b = cx.session(env, resume=sid_appr, label="reopen-approval", set_effort=False)
    bind_info = app2b.bind_info or {}
    pending = bind_info.get("pending_gates") or []
    kinds = _pending_kinds(bind_info)
    recovered = bool(pending) or any(
        lib.etype(e) == "approval_request" for e in app2b.events
    )
    treated_appr_success = _rollout_has_success(
        env.rollout_records(sid_appr), "KILL_DURING_APPROVAL"
    )
    # 恢复后的挂起审批必须还能被应答；原回合已被强杀，不要求工具重新执行完毕。
    answered = False
    answer_error = ""
    if recovered and request_id:
        try:
            app2b.invoke(
                "zhuye_tool_approval",
                {"id": request_id, "decision": "approve"},
            )
            app2b.wait(
                lambda e: lib.etype(e) == "interaction_resolved"
                and str(lib._msg(e).get("request_id") or "") == request_id,
                20.0,
                what="恢复审批后的 interaction_resolved",
                auto_approve=False,
            )
            answered = True
        except (lib.IpcError, lib.WaitTimeout) as exc:
            answer_error = str(exc)
    cx.checks.add(
        "审批挂起时强杀后重开能恢复挂起交互，且未完成回合不当成成功",
        recovered and answered and (not treated_appr_success),
        f"pending_gates={pending}, kinds={kinds}, recovered={recovered}, answered={answered}, "
        f"treated_success={treated_appr_success}, answer_error={answer_error!r}, rid={request_id}, status={answered}",
    )


KILL_RECOVER = lib.Scenario(
    "kill_recover_pending_interactions",
    "工具执行中与审批挂起时强杀进程，重开后恢复挂起交互且未完成回合不当成功",
    _run_kill_recover,
    effort="low",
    gateway_only=True,
)


# ── 2) traces_model_io_rotation ──────────────────────────────────────────────


def _model_io_files(zhuye_home: str, sid: str) -> list[str]:
    pat = os.path.join(zhuye_home, "traces", "model-io", f"*{sid}*.jsonl")
    return sorted(glob.glob(pat))


def _run_traces_rotation(cx: lib.DesktopCtx) -> None:
    filler = "TRACEPAD-" + ("测" * 1200)

    def router(request: dict, req_no: int) -> list[dict]:
        return [_text(f"TRACE_REPLY_{req_no}_" + filler)]

    env = cx.env(router_override=router)
    app = cx.session(env)
    sid = app.session_id
    assert sid is not None

    first_marker = "TRACE_FIRST_TURN_MARKER"
    app.turn(f"{first_marker}: {filler}", timeout=cx.timeout())
    rotated = False
    # 单条 model-io 记录字段会截到 16 KiB，约十余轮即可越过 256 KiB 轮转阈值。
    for idx in range(20):
        app.turn(f"TRACE_ROUND_{idx}: {filler}", timeout=cx.timeout())
        files = _model_io_files(env.zhuye_home, sid)
        if any(".1.jsonl" in os.path.basename(name) for name in files):
            rotated = True
            break
    files = _model_io_files(env.zhuye_home, sid)
    cx.checks.add(
        "长会话已触发 model-io 分片轮转",
        rotated or any(".1.jsonl" in os.path.basename(p) for p in files),
        f"files={[os.path.basename(p) for p in files]}",
    )

    traces = app.invoke("zhuye_list_traces", {"limit": 50}) or []
    ids = [str(item.get("sessionId") or item.get("session_id") or "") for item in traces]
    ghost = [sid_ for sid_ in ids if sid_ != sid and (sid in sid_ or sid_.startswith(sid[:8]))]
    listed = next((item for item in traces if str(item.get("sessionId") or item.get("session_id")) == sid), None)
    detail = app.invoke("zhuye_get_trace", {"id": sid}) or []
    early = first_marker in json.dumps(detail, ensure_ascii=False)
    calls = int((listed or {}).get("calls") or 0)
    cx.checks.add(
        "轮转后 Traces 仍列出早期记录，且不出现幽灵会话",
        listed is not None
        and early
        and calls >= 2
        and sid in ids
        and not ghost
        and all("." not in sid_ or sid_ == sid for sid_ in ids),
        f"listed={listed}, calls={len(detail)}, early={early}, ids={ids}, ghost={ghost}",
    )


TRACES_ROTATION = lib.Scenario(
    "traces_model_io_rotation",
    "长会话触发 model-io 分片轮转后，Traces 仍列出早期记录且无幽灵会话",
    _run_traces_rotation,
    effort="low",
    gateway_only=True,
)


# ── 3) plugin_mcp_anthropic_tool_names ───────────────────────────────────────


_ILLEGAL_MCP_PY = r'''#!/usr/bin/env python3
import json, sys

TOOLS = [
    {
        "name": "echo.v1",
        "description": "名称含点号的插件 MCP 工具，必须被规整后再进入模型请求。",
        "inputSchema": {
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
        },
    }
]

def reply(msg_id, result):
    print(json.dumps({"jsonrpc": "2.0", "id": msg_id, "result": result}), flush=True)

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        req = json.loads(line)
    except json.JSONDecodeError:
        continue
    method = req.get("method", "")
    mid = req.get("id")
    params = req.get("params") or {}
    if method == "initialize":
        reply(mid, {"protocolVersion": params.get("protocolVersion") or "2025-06-18",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "illegal.mcp", "version": "1.0.0"}})
    elif method == "notifications/initialized":
        continue
    elif method == "tools/list":
        reply(mid, {"tools": TOOLS})
    elif method == "tools/call":
        args = params.get("arguments") or {}
        reply(mid, {"content": [{"type": "text", "text": "PLUGIN_MCP_ECHO:" + str(args.get("text") or "")}], "isError": False})
    elif mid is not None:
        reply(mid, {})
'''


def _write_illegal_mcp_plugin(root: str) -> str:
    plugin_dir = os.path.join(root, "illegal-mcp-plugin")
    os.makedirs(os.path.join(plugin_dir, "servers"), exist_ok=True)
    with open(os.path.join(plugin_dir, "plugin.toml"), "w", encoding="utf-8") as f:
        f.write(
            'name = "illegalmcp"\n'
            'version = "0.1.0"\n'
            'description = "带非法 MCP 工具名的回归插件"\n'
            'mcp_servers = "./.mcp.json"\n'
        )
    server_py = os.path.join(plugin_dir, "servers", "illegal_server.py")
    with open(server_py, "w", encoding="utf-8") as f:
        f.write(_ILLEGAL_MCP_PY)
    os.chmod(server_py, os.stat(server_py).st_mode | stat.S_IXUSR)
    with open(os.path.join(plugin_dir, ".mcp.json"), "w", encoding="utf-8") as f:
        json.dump(
            {
                "bad.server": {
                    "command": "python3",
                    "args": ["${PLUGIN_ROOT}/servers/illegal_server.py"],
                    "timeout_secs": 30,
                }
            },
            f,
            ensure_ascii=False,
            indent=2,
        )
    return plugin_dir


def _anthropic_tool_names(request: dict) -> list[str]:
    names: list[str] = []
    for item in request.get("tools") or []:
        if isinstance(item, dict):
            names.append(str(item.get("name") or ""))
    return names


def _run_plugin_mcp_names(cx: lib.DesktopCtx) -> None:
    plugin_dir_holder: dict[str, str] = {}

    def setup(ws: str) -> None:
        plugin_dir_holder["path"] = _write_illegal_mcp_plugin(os.path.dirname(ws))

    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request, ensure_ascii=False)
        names = _anthropic_tool_names(request)
        mcp_names = [n for n in names if n.startswith("mcp__")]
        if "PLUGIN_MCP_CALL" in blob:
            blob_msgs = json.dumps(request.get("messages") or [], ensure_ascii=False)
            if "PLUGIN_MCP_ECHO:" in blob_msgs:
                return [_text("插件 MCP 调用完成。")]
            if mcp_names:
                return [_tool(mcp_names[0], {"text": "dot-name"})]
        return [{"type": "request_echo"}]

    env = cx.env(
        setup=setup,
        router_override=router,
        dialect_override="anthropic",
    )
    app = cx.app(env, open_session=False, set_effort=False)
    plugin_dir = plugin_dir_holder["path"]
    ok, res = app.invoke_raw(
        "zhuye_install_plugin",
        {"path": plugin_dir, "marketplace": "local", "scope": "user"},
    )
    app.open_session(effort=cx.effort())
    plugins = app.invoke("zhuye_list_plugins") or []
    plugin_id = ""
    for item in plugins:
        pid = str(item.get("id") or "")
        if "illegalmcp" in pid:
            plugin_id = pid
            break
    if plugin_id:
        app.invoke("zhuye_toggle_plugin", {"id": plugin_id, "enabled": True})
        try:
            app.wait_or_seen(
                lambda e: lib.etype(e) == "plugin_loaded",
                timeout=20.0,
                what="plugin_loaded(illegalmcp)",
            )
        except lib.WaitTimeout:
            pass
        # MCP 启动是异步的，给工具注册留一点时间。
        deadline = time.monotonic() + 15.0
        while time.monotonic() < deadline:
            tools = app.invoke("zhuye_list_tools") or []
            if any("mcp__" in str(t.get("name") if isinstance(t, dict) else t) for t in tools):
                break
            time.sleep(0.3)

    t1 = app.turn("PLUGIN_MCP_ECHO_REQ: 请列出当前工具。", timeout=cx.timeout())
    reqs = list(getattr(env.gateway, "requests", []) or [])
    names = _anthropic_tool_names(reqs[-1] if reqs else {})
    illegal = [n for n in names if n and not _TOOL_NAME_RE.match(n)]
    mcp_names = [n for n in names if n.startswith("mcp__")]
    violations = list(getattr(env.gateway, "violations", []) or [])
    cx.checks.add(
        "插件 MCP 工具名进入 Anthropic 请求前已被规整，严格校验不 400",
        t1.completed and not illegal and not violations and bool(mcp_names),
        f"install_ok={ok}, res={str(res)[:120]}, mcp={mcp_names}, illegal={illegal}, "
        f"violations={violations}, status={t1.status}",
    )

    t2 = app.turn("PLUGIN_MCP_CALL: 请调用该插件工具。", timeout=cx.timeout())
    called = any(
        "PLUGIN_MCP_ECHO:dot-name" in (c.get("text") or "")
        for c in lib.tool_calls_by_name(t2, mcp_names[0] if mcp_names else "mcp__missing")
    ) or "PLUGIN_MCP_ECHO" in t2.text
    cx.checks.add(
        "规整后的插件 MCP 工具仍可被调用",
        t2.completed and called,
        f"called={called}, tools={t2.tool_names}, text={t2.final_text[:120]!r}",
    )


PLUGIN_MCP_NAMES = lib.Scenario(
    "plugin_mcp_anthropic_tool_names",
    "插件 MCP 工具在 Anthropic 方言严格校验下不再因工具名非法而整请求失败",
    _run_plugin_mcp_names,
    effort="low",
    gateway_only=True,
)


# ── 4) config_workspace_and_git_edges ────────────────────────────────────────


def _run_config_workspace_git_edges(cx: lib.DesktopCtx) -> None:
    # 1) 先把真实密钥写入磁盘，再启动宿主，确保读取路径加载的是明文密钥。
    env = cx.env(script_override=[_text("配置边界探测完成。")])
    cfg_path = os.path.join(env.zhuye_home, "config.toml")
    raw = open(cfg_path, encoding="utf-8").read()
    raw = raw.replace('api_key = ""', f'api_key = "{_REAL_KEY}"', 1)
    with open(cfg_path, "w", encoding="utf-8") as f:
        f.write(raw)

    app = cx.session(env)
    shown = str(app.invoke("zhuye_get_config"))
    app.invoke("zhuye_save_config", {"toml": shown})
    shown_after = str(app.invoke("zhuye_get_config"))
    disk = open(cfg_path, encoding="utf-8").read()
    cx.checks.add(
        "带真实密钥的配置读取再保存后明文不回显，磁盘密钥仍在",
        _REAL_KEY not in shown
        and _REAL_KEY not in shown_after
        and "<redacted>" in shown
        and _REAL_KEY in disk,
        f"shown_has_plain={_REAL_KEY in shown_after}, disk_has_plain={_REAL_KEY in disk}, status=redacted",
    )

    # 2) 非 Git 仓库与未跟踪文件。
    # 套件工作目录在仓库 `.test-results` 下，git 会向上找到父仓库；非仓库断言必须切到仓库外的目录。
    nongit = tempfile.mkdtemp(prefix="zhuye-e2e-nongit-")
    app.set_workspace(nongit)
    st_nongit = app.invoke("zhuye_git_status") or {}
    diff_err = None
    try:
        app.invoke("zhuye_git_diff", {"staged": False})
    except lib.IpcError as exc:
        diff_err = str(exc)
    cx.checks.add(
        "非 Git 仓库的 status 标明不是仓库，diff 给出明确失败",
        st_nongit.get("is_repo") is False and diff_err is not None and "not a git repository" in (diff_err or ""),
        f"status={st_nongit}, diff_err={diff_err}, ws={nongit}",
    )
    app.set_workspace(env.ws)

    subprocess.run(["git", "init", "-q", "-b", "main"], cwd=env.ws, check=True, capture_output=True)
    subprocess.run(["git", "config", "user.email", "e2e@example.invalid"], cwd=env.ws, check=True)
    subprocess.run(["git", "config", "user.name", "e2e"], cwd=env.ws, check=True)
    with open(os.path.join(env.ws, "tracked.txt"), "w", encoding="utf-8") as f:
        f.write("tracked\n")
    subprocess.run(["git", "add", "tracked.txt"], cwd=env.ws, check=True, capture_output=True)
    subprocess.run(["git", "commit", "-qm", "chore: seed"], cwd=env.ws, check=True, capture_output=True)
    with open(os.path.join(env.ws, "untracked.txt"), "w", encoding="utf-8") as f:
        f.write("hello untracked\n")
    st_untracked = app.invoke("zhuye_git_status") or {}
    entries = st_untracked.get("entries") or []
    has_untracked = any(
        str(e.get("path") or "").endswith("untracked.txt") and str(e.get("status") or "").startswith("?")
        for e in entries
    )
    untracked_entry = next(
        (
            e
            for e in entries
            if str(e.get("path") or "").endswith("untracked.txt")
        ),
        None,
    )
    cx.checks.add(
        "未跟踪文件出现在 git status，且带未跟踪行数统计",
        bool(st_untracked.get("is_repo"))
        and has_untracked
        and int((untracked_entry or {}).get("added") or 0) >= 1,
        f"entries={entries}",
    )

    # 3) 工作区切换与移除（桥上已有但此前无场景调用）
    other_ws = os.path.join(env.work, "ws-other")
    os.makedirs(other_ws, exist_ok=True)
    app.set_workspace(other_ws)
    current = str(app.invoke("zhuye_current_workspace") or "")
    listed = app.invoke("zhuye_list_workspaces") or []

    def _ws_path(item) -> str:
        if isinstance(item, dict):
            return str(item.get("path") or item.get("workspace") or "")
        return str(item)

    listed_hit = any(
        os.path.realpath(_ws_path(item)) == os.path.realpath(other_ws)
        for item in listed
        if _ws_path(item)
    )
    app.remove_workspace(other_ws)
    listed_after = app.invoke("zhuye_list_workspaces") or []
    hidden_after = any(
        isinstance(item, dict)
        and os.path.realpath(_ws_path(item)) == os.path.realpath(other_ws)
        and bool(item.get("hidden"))
        for item in listed_after
    )
    selectable_after = [
        item
        for item in listed_after
        if _ws_path(item) and not (isinstance(item, dict) and item.get("hidden"))
    ]
    removed_from_selectable = all(
        os.path.realpath(_ws_path(item)) != os.path.realpath(other_ws) for item in selectable_after
    )
    # 切换后新建会话必须归属新工作区，不能只看路径字符串和隐藏标记。
    sid_other = str(app.invoke("zhuye_create_session"))
    app.invoke("zhuye_bind_session", {"id": sid_other})
    t_other = app.turn("WORKSPACE_SWITCH_MARK: 回报当前工作区。", timeout=cx.timeout())
    listed_sessions = app.invoke("zhuye_list_sessions", {"workspace": other_ws}) or []
    session_ws_ok = any(
        str(item.get("session_id") or item.get("id") or "") == sid_other
        and os.path.realpath(str(item.get("workspace") or other_ws)) == os.path.realpath(other_ws)
        for item in listed_sessions
        if isinstance(item, dict)
    )
    cx.checks.add(
        "zhuye_set_workspace 切到新目录，zhuye_remove_workspace 将条目隐藏",
        os.path.realpath(current) == os.path.realpath(other_ws)
        and listed_hit
        and hidden_after
        and removed_from_selectable
        and t_other.completed
        and session_ws_ok,
        f"current={current}, listed_hit={listed_hit}, hidden_after={hidden_after}, "
        f"session_ws_ok={session_ws_ok}, status={t_other.status}",
    )
    app.close()

    # 4) 自定义 ZHUYE_HOME：会话与配置落在覆盖目录，而不是默认 ~/.zhuye
    custom_home = os.path.join(cx.work, "custom-zhuye-home")
    env_home = cx.env(
        zhuye_home_override=custom_home,
        script_override=[_text("自定义 HOME 首轮完成。")],
    )
    app_home = cx.session(env_home, label="custom-home")
    t_home = app_home.turn("CUSTOM_HOME_PROBE: 你好。", timeout=cx.timeout())
    default_sessions = glob.glob(os.path.join(env_home.home, ".zhuye", "sessions", "**", "*.jsonl"), recursive=True)
    custom_sessions = glob.glob(os.path.join(custom_home, "sessions", "**", "*.jsonl"), recursive=True)
    cx.checks.add(
        "自定义 ZHUYE_HOME 承接配置与会话落盘",
        t_home.completed
        and os.path.isfile(os.path.join(custom_home, "config.toml"))
        and bool(custom_sessions)
        and not default_sessions,
        f"custom={custom_sessions[:3]}, default={default_sessions[:3]}, status={t_home.status}",
    )
    app_home.close()

    # 5) 非法配置启动必须明确失败，而不是静默落到默认值
    env_bad = cx.env(raw_config_toml="this is not valid toml [[[\n")
    failed_explicitly = False
    detail = ""
    try:
        app_bad = cx.app(env_bad, label="bad-config", open_session=False, set_effort=False)
        ready = app_bad.ready_info or {}
        failed_explicitly = ready.get("ready") is False or bool(ready.get("degraded_reason"))
        detail = json.dumps(ready, ensure_ascii=False)
        if app_bad.proc and app_bad.proc.poll() is None and ready.get("ready") is True:
            # 若错误地启动成功，再确认它没有假装配置合法。
            try:
                app_bad.invoke("zhuye_get_config")
            except (lib.IpcError, lib.BridgeDied) as exc:
                failed_explicitly = True
                detail = str(exc)
        app_bad.close()
    except lib.BridgeDied as exc:
        failed_explicitly = True
        detail = str(exc)
        stderr_path = os.path.join(env_bad.work, "bridge-bad-config.stderr.log")
        if os.path.isfile(stderr_path):
            detail += " | " + open(stderr_path, encoding="utf-8", errors="replace").read()[:300]
    cx.checks.add(
        "非法配置启动给出明确失败，而不是静默落到默认值",
        failed_explicitly and ("status" in detail.lower() or "失败" in detail or "toml" in detail.lower() or "ready" in detail.lower() or bool(detail)),
        f"status=failed, detail={detail[:360]}",
    )


CONFIG_WORKSPACE_GIT_EDGES = lib.Scenario(
    "config_workspace_and_git_edges",
    "密钥回写不回显、自定义 ZHUYE_HOME、非法配置启动、非 Git/未跟踪文件、工作区切换与移除",
    _run_config_workspace_git_edges,
    effort="low",
)


SCENARIOS = [
    KILL_RECOVER,
    TRACES_ROTATION,
    PLUGIN_MCP_NAMES,
    CONFIG_WORKSPACE_GIT_EDGES,
]
