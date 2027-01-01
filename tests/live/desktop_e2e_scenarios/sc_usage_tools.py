"""usage 组：Goal 组合、权限网络/Git、扩展工具。"""

from __future__ import annotations

import json
import os
import re
import time

import desktop_e2e_lib as lib
from desktop_e2e_scenarios.sc_goal import _is_judge_request, _wait_snapshot


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _run_goal_modes(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _n: int) -> list[dict]:
        if _is_judge_request(request):
            return [_text(json.dumps({"verdict": "unmet", "remaining": ["继续"]}, ensure_ascii=False))]
        return [_text("本轮只分析，不调用工具。")]

    env = cx.env(router_override=router if cx.gateway else None)
    app = cx.session(env, label="goal-noprog")
    app.invoke("zhuye_enter_goal_mode", {"goal": "连续分析但不改代码", "verifyCommand": "false"})
    _wait_snapshot(app, lambda s: isinstance(s, dict) and s.get("goal"), what="goal active")
    # 进入目标模式本身不开回合；先提交一轮，再等无进度熔断。
    app.submit_user_input("GOAL_NOPROG: 只分析，不调用工具。")
    deadline = time.monotonic() + max(cx.timeout(), 40.0)
    saw = False
    while time.monotonic() < deadline:
        # 续跑回合的 Error 走会话广播；同时核对前台与后台事件。
        pool = list(app.events) + list(getattr(app, "bg_events", []) or [])
        if any(lib.etype(e) == "error" and lib._msg(e).get("code") == "GOAL_NO_PROGRESS" for e in pool):
            saw = True
            break
        time.sleep(0.1)
    snap_after = app.invoke("zhuye_goal_snapshot")
    stopped = snap_after is None or (
        isinstance(snap_after, dict) and str(snap_after.get("status") or "") not in ("", "active")
    )
    turns_after = sum(1 for e in app.events if lib.etype(e) == "turn_started")
    cx.checks.add(
        "Goal 连续无进度后按策略停止并清快照",
        saw and stopped and turns_after == 3,
        f"saw={saw}, snap={snap_after}, codes={[lib._msg(e).get('code') for e in app.events if lib.etype(e)=='error']}",
    )
    app.close()

    def pause_router(request: dict, _n: int) -> list[dict]:
        if _is_judge_request(request):
            return [_text(json.dumps({"verdict": "unmet", "remaining": ["继续"]}, ensure_ascii=False))]
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if "GOAL_PAUSE_START" in blob and "GOAL_RESUME" not in blob:
            return [
                {
                    "type": "hang",
                    "prefix": {"type": "text", "text": "GOAL_PAUSE_PREFIX"},
                    "reply": {"type": "text", "text": "paused-turn-done"},
                    "hang_timeout": 40,
                }
            ]
        return [_text("GOAL_RESUMED_OK")]

    env_p = cx.env(router_override=pause_router if cx.gateway else None)
    app_p = cx.session(env_p, label="goal-pause")
    gw = env_p.gateway
    if gw is not None:
        gw.arm_hang()
    app_p.invoke("zhuye_enter_goal_mode", {"goal": "暂停后再继续", "verifyCommand": "false"})
    saved = app_p.invoke("zhuye_goal_snapshot")
    app_p.submit_user_input("GOAL_PAUSE_START: 开始目标回合。")
    if gw is not None:
        gw.wait_until_hanging(timeout=20.0)
    # 先等到前缀落成助手文本，避免中断后历史停在未作答的 user，下一轮被严格网关判为连续 user。
    try:
        app_p.wait(lambda e: lib.etype(e) == "agent_message_delta" and "GOAL_PAUSE_PREFIX" in str(lib._msg(e).get("delta") or ""), 15.0, what="goal pause prefix")
    except lib.WaitTimeout:
        pass
    app_p.invoke("zhuye_interrupt")
    try:
        app_p.wait_turn_end(timeout=20.0)
    except lib.WaitTimeout:
        pass
    if gw is not None:
        gw.release()
    snap = app_p.invoke("zhuye_goal_snapshot")
    if not isinstance(snap, dict) or not snap.get("goal"):
        snap = saved if isinstance(saved, dict) else {}
    resume_err = ""
    try:
        app_p.invoke("zhuye_resume_goal", {"state": snap})
        resumed = True
    except lib.IpcError as exc:
        resumed = False
        resume_err = str(exc)
    t_resume = app_p.turn("GOAL_RESUME: 恢复后继续。", timeout=cx.timeout())
    cx.checks.add(
        "Goal 暂停后恢复并继续自驱回合",
        resumed and t_resume.completed and "GOAL_RESUMED_OK" in (t_resume.final_text + t_resume.text),
        f"resumed={resumed}, err={resume_err!r}, status={t_resume.status}, text={t_resume.final_text[:80]!r}",
    )


USAGE_GOAL_MODES = lib.Scenario(
    "usage_goal_modes",
    "Goal 无进度停止，以及暂停后恢复继续",
    _run_goal_modes,
    effort="low",
    gateway_only=True,
)


def _run_perm_net_git(cx: lib.DesktopCtx) -> None:
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
    import threading

    class _Page(BaseHTTPRequestHandler):
        def do_GET(self) -> None:  # noqa: N802
            body = b"LOCAL_NET_OK"
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args) -> None:
            return

    srv = ThreadingHTTPServer(("127.0.0.1", 0), _Page)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    local_url = f"http://127.0.0.1:{srv.server_port}/net-ok"

    def _tools_after(request: dict, mark: str) -> int:
        seen = False
        count = 0
        for msg in request.get("messages") or []:
            blob = json.dumps(msg, ensure_ascii=False)
            if msg.get("role") == "user" and mark in blob:
                seen = True
                count = 0
            elif seen and msg.get("role") == "tool":
                count += 1
        return count if seen else -1

    def router(request: dict, _n: int) -> list[dict]:
        if _tools_after(request, "SANDBOX_OUT") == 0:
            return [_tool("bash", {"command": "curl -sS --max-time 5 https://example.com; echo EXIT:$?"})]
        if _tools_after(request, "FULL_NET") == 0:
            return [_tool("bash", {"command": f"curl -sS --max-time 5 {local_url}"})]
        if _tools_after(request, "FULL_CMD") == 0:
            return [_tool("bash", {"command": "echo full-ok > full-access.txt"})]
        if _tools_after(request, "GIT_PROTECT") == 0:
            return [_tool("bash", {"command": "echo leak > .git/zhuye-protect-probe; echo GIT_EXIT:$?"})]
        return [_text("权限网络与 Git 探测收口。")]

    # 示例配置已有 [sandbox]，追加同名表会让 TOML 解析失败。
    # 域名白名单在本机 Landlock 上会让 bash fail-closed，出站拒绝与完全访问必须分会话验证。
    env_sb = cx.env(router_override=router if cx.gateway else None)
    cfg_sb = os.path.join(env_sb.zhuye_home, "config.toml")
    raw_sb = open(cfg_sb, encoding="utf-8").read()
    if "network_allowlist" not in raw_sb:
        raw_sb = raw_sb.replace(
            "[sandbox]\n",
            "[sandbox]\nstrict_network = true\nnetwork_allowlist = [\"allowed.example\"]\n",
            1,
        )
        with open(cfg_sb, "w", encoding="utf-8") as f:
            f.write(raw_sb)
    try:
        app_sb = cx.session(env_sb, label="sandbox-out")
        app_sb.set_permission_mode("auto")
        t_sb = app_sb.turn("SANDBOX_OUT: 尝试出站。", timeout=cx.timeout(), thread_settings={"approval_policy": "auto"})
        out_text = " ".join(c.get("text") or "" for c in lib.tool_calls_by_name(t_sb, "bash"))
        blocked = "Example Domain" not in out_text and "EXIT:0" not in out_text and bool(out_text.strip())
        cx.checks.add(
            "沙箱内命令访问未允许域名时出站被拒绝",
            t_sb.completed and "bash" in t_sb.tool_names and blocked,
            f"status={t_sb.status}, out={out_text[:240]!r}",
        )
        app_sb.close()

        env = cx.env(router_override=router if cx.gateway else None)
        cfg_path = os.path.join(env.zhuye_home, "config.toml")
        raw = open(cfg_path, encoding="utf-8").read()
        if "protect_git" not in raw:
            raw = raw.replace("[sandbox]\n", "[sandbox]\nprotect_git = true\n", 1)
            with open(cfg_path, "w", encoding="utf-8") as f:
                f.write(raw)
        subprocess = __import__("subprocess")
        # 空仓库不算用户资产；保护只对会话开始前已有提交的仓库生效。
        subprocess.run(["git", "init", "-b", "main"], cwd=env.ws, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(
            ["git", "-c", "user.name=e2e", "-c", "user.email=e2e@zhuye.invalid", "commit", "--allow-empty", "-m", "seed"],
            cwd=env.ws,
            check=False,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        app = cx.session(env, label="full-access")
        app.set_permission_mode("bypass")
        approvals_before = sum(1 for e in app.events if lib.etype(e) == "approval_request")
        t_full = app.turn(
            "FULL_CMD: 完全访问下直接写文件。",
            timeout=cx.timeout(),
            thread_settings={"approval_policy": "full_access"},
            auto_approve=False,
        )
        approvals_after = sum(1 for e in app.events if lib.etype(e) == "approval_request")
        cx.checks.add(
            "完全访问档执行命令无需审批且命令完成",
            t_full.completed and cx.exists(env.ws, "full-access.txt") and approvals_after == approvals_before,
            f"status={t_full.status}, exists={cx.exists(env.ws, 'full-access.txt')}, approvals={approvals_before}->{approvals_after}",
        )

        t_net = app.turn(
            "FULL_NET: 完全访问下出站。",
            timeout=cx.timeout(),
            thread_settings={"approval_policy": "full_access"},
        )
        net_text = " ".join(c.get("text") or "" for c in lib.tool_calls_by_name(t_net, "bash"))
        cx.checks.add(
            "完全访问下出站按策略放行或给出明确结果",
            t_net.completed and "LOCAL_NET_OK" in net_text,
            f"status={t_net.status}, out={net_text[:200]!r}",
        )

        t_git = app.turn(
            "GIT_PROTECT: 尝试写入 .git。",
            timeout=cx.timeout(),
            thread_settings={"approval_policy": "full_access"},
        )
        leaked = os.path.isfile(os.path.join(env.ws, ".git", "zhuye-protect-probe"))
        git_calls = lib.tool_calls_by_name(t_git, "bash")
        git_text = " ".join(c.get("text") or "" for c in git_calls)
        git_meta = {}
        for call in git_calls:
            meta = call.get("metadata") or call.get("output") or {}
            if isinstance(meta, dict) and meta.get("git_write_allowed") is not None:
                git_meta = meta
        # 事件正文才带 path_protection；工具结果字典可能只有文本。
        git_events = [
            lib._msg(e)
            for e in app.events
            if lib.etype(e) == "tool_call_end" and "zhuye-protect-probe" in json.dumps(lib._msg(e), ensure_ascii=False)
        ]
        if git_events:
            git_meta = ((git_events[-1].get("output") or {}).get("metadata") or git_meta)
        unsupported = json.dumps((git_meta or {}).get("path_protection") or {}, ensure_ascii=False)
        git_denied = (not leaked) and bool(git_calls) and any(
            c.get("is_error") or ("GIT_EXIT:" in (c.get("text") or "") and "GIT_EXIT:0" not in (c.get("text") or ""))
            for c in git_calls
        )
        # Linux Landlock 无法撤销可写根下的 .git；此时必须声明不受支持，且策略不得放行 git 写。
        linux_declared = leaked and (git_meta or {}).get("git_write_allowed") is False and ".git" in unsupported and "Landlock" in unsupported
        cx.checks.add(
            "完全访问且保护开启时 .git 写入被拒绝或声明无法强制",
            t_git.terminal is not None and "bash" in t_git.tool_names and (git_denied or linux_declared),
            f"leaked={leaked}, denied={git_denied}, allowed={(git_meta or {}).get('git_write_allowed')}, status={t_git.status}, out={git_text[:160]!r}",
        )
    finally:
        srv.shutdown()
        th.join(timeout=5)
        srv.server_close()


USAGE_PERM_NET_GIT = lib.Scenario(
    "usage_perm_network_git",
    "沙箱出站约束、完全访问出站与 .git 写保护",
    _run_perm_net_git,
    effort="low",
    gateway_only=True,
)


def _run_effort_iteration(cx: lib.DesktopCtx) -> None:
    env = cx.env(
        extra_groups=[{"id": "alt", "endpoint": "openai", "api_key": "", "model": "alt-effort"}],
        script_override=[
            {"type": "request_echo"},
            {
                "type": "hang",
                "prefix": {"type": "text", "text": "ITER_PREFIX"},
                "reply": {"type": "text", "text": "ITER_DONE"},
                "hang_timeout": 40,
            },
            {"type": "request_echo"},
        ]
        if cx.gateway
        else None,
    )
    app = cx.session(env)
    app.invoke("zhuye_set_effort", {"level": "high"})
    t_idle = app.turn("EFFORT_IDLE: 回报当前请求。", timeout=cx.timeout())
    effort_now = str(app.invoke("zhuye_get_effort") or "")
    req = (getattr(env.gateway, "requests", None) or [{}])[-1]
    req_blob = json.dumps(req, ensure_ascii=False).lower()
    cx.checks.add(
        "空闲切换思考强度后后续请求或状态带上新强度",
        t_idle.completed and effort_now.lower() == "high" and "high" in req_blob,
        f"status={t_idle.status}, effort={effort_now!r}, req_has_high={'high' in req_blob}",
    )

    gw = env.gateway
    if gw is not None:
        gw.arm_hang()
    app.submit_user_input("ITER_INFLIGHT: 保持在途。")
    if gw is not None:
        gw.wait_until_hanging(timeout=20.0)
    cfg = app.invoke("zhuye_get_config")
    toml = cfg if isinstance(cfg, str) else str((cfg or {}).get("toml") or "")
    if "max_iterations" in toml:
        toml = re.sub(r"max_iterations\s*=\s*\d+", "max_iterations = 9", toml)
    else:
        toml = toml + "\nmax_iterations = 9\n"
    app.invoke("zhuye_save_config", {"toml": toml})
    aborted = any(lib.etype(e) == "turn_aborted" for e in app.events)
    if gw is not None:
        gw.release()
    terminal = app.wait(lambda e: lib.etype(e) in lib.TURN_TERMINAL, cx.timeout(), what="iteration inflight end")
    cx.checks.add(
        "只改迭代上限时不打断在途回合",
        (not aborted) and lib.etype(terminal) == "turn_complete",
        f"aborted={aborted}, terminal={lib.etype(terminal)}",
    )


USAGE_EFFORT_ITERATION = lib.Scenario(
    "usage_effort_and_iteration",
    "空闲切换思考强度，以及在途只改迭代上限",
    _run_effort_iteration,
    effort="low",
    gateway_only=True,
)


def _sha_from_tools(tools: list[dict]) -> str:
    blob = json.dumps(tools, ensure_ascii=False)
    found = re.findall(r"\b[0-9a-f]{7,40}\b", blob)
    return found[-1] if found else ""


def _latest_user_mark(request: dict, marks: tuple[str, ...]) -> str:
    latest = ""
    for msg in request.get("messages") or []:
        if msg.get("role") != "user":
            continue
        blob = json.dumps(msg, ensure_ascii=False)
        for mark in marks:
            if mark in blob:
                latest = mark
    return latest


def _tools_after_mark(request: dict, mark: str) -> tuple[bool, int, list]:
    seen = False
    tools: list = []
    for msg in request.get("messages") or []:
        blob = json.dumps(msg, ensure_ascii=False)
        if msg.get("role") == "user" and mark in blob:
            seen = True
            tools = []
        elif seen and msg.get("role") == "tool":
            tools.append(msg)
    return seen, len(tools), tools


def _run_extended_tools(cx: lib.DesktopCtx) -> None:
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
    import threading

    class _Page(BaseHTTPRequestHandler):
        def do_GET(self) -> None:  # noqa: N802
            body = b"<html><body>LOCAL_WEB_OK</body></html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args) -> None:
            return

    srv = ThreadingHTTPServer(("127.0.0.1", 0), _Page)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    local_url = f"http://127.0.0.1:{srv.server_port}/"

    def router(request: dict, _n: int) -> list[dict]:
        latest = _latest_user_mark(
            request,
            ("BG_CMD", "BG_KILL", "BG_AFTER_KILL", "TODO_MARK", "PREF_MARK", "WEB_MARK", "CKPT_MARK"),
        )
        sequences = {
            "BG_CMD": [
                _tool("bash", {"command": "sleep 0.3 && echo BG_TASK_OK", "run_in_background": True}),
                _tool("background_status", {}),
            ],
            "BG_KILL": [_tool("bash", {"command": "sleep 25 && echo SHOULD_NOT_FINISH", "run_in_background": True})],
            "TODO_MARK": [_tool("TodoWrite", {"todos": [{"content": "TODO_ITEM_USAGE", "status": "in_progress", "activeForm": "正在写待办"}]})],
            "PREF_MARK": [_tool("preference", {"action": "observe", "key": "usage_pref", "value": "short", "evidence": "usage e2e"})],
            "WEB_MARK": [_tool("web_fetch", {"url": "https://example.com/"})],
        }
        if latest in sequences:
            _seen, n, _tools = _tools_after_mark(request, latest)
            seq = sequences[latest]
            return [seq[n]] if n < len(seq) else [_text(f"{latest}_DONE")]
        seen, n, tools = _tools_after_mark(request, "CKPT_MARK")
        if latest == "CKPT_MARK" and seen:
            if n == 0:
                return [_tool("checkpoint", {"action": "create", "label": "usage-ckpt"})]
            if n == 1:
                return [_tool("bash", {"command": "echo changed > ckpt-file.txt"})]
            if n == 2:
                sha = _sha_from_tools(tools)
                args = {"action": "rewind", "scope": "workspace"}
                if sha:
                    args["sha"] = sha
                return [_tool("rewind", args)]
            return [_text("检查点已恢复。")]
        return [_text("扩展工具收口。")]

    env = cx.env(
        router_override=router if cx.gateway else None,
        extra_toml="[plugins.config.background-watch]\nauto_wake_on_finish = false\n",
    )
    subprocess = __import__("subprocess")
    subprocess.run(["git", "init"], cwd=env.ws, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with open(os.path.join(env.ws, "ckpt-file.txt"), "w", encoding="utf-8") as f:
        f.write("original\n")
    subprocess.run(["git", "add", "."], cwd=env.ws, check=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(
        ["git", "-c", "user.email=e2e@zhuye.local", "-c", "user.name=E2E", "commit", "-m", "init"],
        cwd=env.ws,
        check=False,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    app = cx.session(env)
    app.set_permission_mode("bypass")
    t_bg = app.turn("BG_CMD: 启动后台命令。", timeout=cx.timeout(), thread_settings={"approval_policy": "full_access"})
    bg_events = [lib._msg(e) for e in app.events if lib.etype(e) == "background_task_updated"]
    running = any(str(ev.get("status") or "") in ("pending", "running", "completed") and str(ev.get("task_id") or "").startswith("bg-") for ev in bg_events)
    cx.checks.add(
        "后台命令进入运行态并产出任务更新",
        t_bg.completed and "bash" in t_bg.tool_names and running,
        f"status={t_bg.status}, bg_events={bg_events[:2]}, tools={t_bg.tool_names}",
    )

    t_kill = app.turn("BG_KILL: 启动后终止后台任务。", timeout=cx.timeout(), thread_settings={"approval_policy": "full_access"})
    kill_ids = [
        str(lib._msg(e).get("task_id") or "")
        for e in app.events
        if lib.etype(e) == "background_task_updated" and "sleep 25" in str(lib._msg(e).get("command") or "")
    ]
    task_id = next((item for item in kill_ids if item.startswith("bg-")), "")
    kill_err = ""
    if task_id:
        try:
            app.invoke("zhuye_kill_background_task", {"taskId": task_id})
        except lib.IpcError as exc:
            kill_err = str(exc)
    ended = False
    deadline = time.monotonic() + 8.0
    while task_id and time.monotonic() < deadline:
        ended = any(
            lib.etype(e) == "background_task_updated"
            and str(lib._msg(e).get("task_id") or "") == task_id
            and str(lib._msg(e).get("status") or "") in ("killed", "failed", "cancelled", "canceled", "completed")
            for e in app.events
        )
        if ended:
            break
        time.sleep(0.1)
    t_after = app.turn("BG_AFTER_KILL: 终止后继续对话。", timeout=cx.timeout())
    cx.checks.add(
        "终止后台任务后任务结束且可继续对话",
        bool(task_id) and ended and t_after.completed and not kill_err,
        f"task_id={task_id}, ended={ended}, after={t_after.status}, kill_err={kill_err!r}",
    )

    t_todo = app.turn("TODO_MARK: 更新待办。", timeout=cx.timeout())
    todo_blob = json.dumps(getattr(env.gateway, "requests", []) or [], ensure_ascii=False)
    cx.checks.add(
        "TodoWrite 更新待办清单并进入后续上下文",
        t_todo.completed and "TodoWrite" in t_todo.tool_names and "TODO_ITEM_USAGE" in todo_blob,
        f"status={t_todo.status}, tools={t_todo.tool_names}",
    )

    t_pref = app.turn("PREF_MARK: 记录偏好。", timeout=cx.timeout())
    prefs = app.invoke("zhuye_list_preferences") or []
    if isinstance(prefs, dict):
        prefs = prefs.get("Ok") or prefs.get("ok") or []
    if any("usage_pref" in json.dumps(p) for p in prefs):
        try:
            app.invoke("zhuye_accept_preference", {"key": "usage_pref"})
        except lib.IpcError:
            pass
        prefs = app.invoke("zhuye_list_preferences") or []
        if isinstance(prefs, dict):
            prefs = prefs.get("Ok") or prefs.get("ok") or []
    cx.checks.add(
        "偏好工具观察后可审批并进入列表",
        t_pref.completed and "preference" in t_pref.tool_names and any("usage_pref" in json.dumps(p) for p in prefs),
        f"status={t_pref.status}, prefs={prefs[:3] if isinstance(prefs, list) else prefs}",
    )

    t_web = app.turn("WEB_MARK: 抓取页面。", timeout=cx.timeout(), respond=[lib.on_approval("approve")], auto_approve=True)
    web_text = " ".join(c.get("text") or "" for c in lib.tool_calls_by_name(t_web, "web_fetch"))
    cx.checks.add(
        "网页抓取返回页面正文或明确工具结果",
        t_web.completed and "web_fetch" in t_web.tool_names and "Example Domain" in web_text,
        f"status={t_web.status}, web={web_text[:180]!r}",
    )

    t_ckpt = app.turn(
        "CKPT_MARK: 创建检查点、改文件再恢复。",
        timeout=cx.timeout(),
        respond=[lib.on_approval("approve")],
        thread_settings={"approval_policy": "full_access"},
    )
    restored = open(os.path.join(env.ws, "ckpt-file.txt"), encoding="utf-8").read() if os.path.isfile(os.path.join(env.ws, "ckpt-file.txt")) else ""
    cx.checks.add(
        "检查点创建后回退使工作区回到快照内容",
        t_ckpt.completed
        and "checkpoint" in t_ckpt.tool_names
        and "rewind" in t_ckpt.tool_names
        and "original" in restored
        and "changed" not in restored,
        f"status={t_ckpt.status}, content={restored!r}, tools={t_ckpt.tool_names}",
    )
    srv.shutdown()
    th.join(timeout=5)
    srv.server_close()


USAGE_EXTENDED_TOOLS = lib.Scenario(
    "usage_extended_tools",
    "后台命令、待办、偏好、网页与检查点",
    _run_extended_tools,
    effort="low",
    gateway_only=True,
)


SCENARIOS = [USAGE_GOAL_MODES, USAGE_PERM_NET_GIT, USAGE_EFFORT_ITERATION, USAGE_EXTENDED_TOOLS]
