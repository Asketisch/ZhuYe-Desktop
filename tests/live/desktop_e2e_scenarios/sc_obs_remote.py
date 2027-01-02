"""obs_remote 组场景：可观测审计（Activity/Traces/Spans/Stats/费率卡）+ 远程 SSH 会话与状态 HTTP 鉴权。

- `activity_traces_spans_stats`: `[telemetry] enabled = true` 真实回合后核对
  `zhuye_list_activity` / `search_activity` / `activity_count` / `clear_activity` +
  `zhuye_list_traces` / `get_trace` + `zhuye_list_span_logs` / `read_span_log` +
  `zhuye_session_stats` / `all_model_usage` / `model_rate_cards`;
- `remote_ssh_and_status_server`(`gateway_only=True`):
  - 用独立临时可执行 `stub-ssh`（注入 `ZHUYE_REMOTE_SSH_BIN`）驱动 `zhuye_remote_host_save/hosts/test/connect/sessions/bind/submit/disconnect/remove`;
  - `zhuye_update_remote_config` + `zhuye_status_server_start/state/stop` + HTTP 401/401/200 鉴权闭环;
  - 验证无头模式下 `zhuye_browser_status` / `zhuye_browser_env` 非崩溃边界语义。
"""

from __future__ import annotations

import json
import os
import stat
import sys
import time
import urllib.error
import urllib.request

import desktop_e2e_lib as lib


def _listening_ports_of(pid: int, ports: tuple[int, ...]) -> list[int]:
    """返回指定进程正在监听的候选端口，避免把并行场景的端口误判成本会话。"""
    if pid <= 0:
        return []
    want = set(ports)
    inodes: dict[str, int] = {}
    for table in ("/proc/net/tcp", "/proc/net/tcp6"):
        try:
            lines = open(table, encoding="utf-8").read().splitlines()[1:]
        except OSError:
            continue
        for line in lines:
            parts = line.split()
            if len(parts) < 10 or parts[3] != "0A":
                continue
            port = int(parts[1].split(":")[1], 16)
            if port in want:
                inodes[parts[9]] = port
    found: list[int] = []
    fd_dir = f"/proc/{pid}/fd"
    try:
        names = os.listdir(fd_dir)
    except OSError:
        return []
    for name in names:
        try:
            target = os.readlink(os.path.join(fd_dir, name))
        except OSError:
            continue
        if target.startswith("socket:[") and target[8:-1] in inodes:
            found.append(inodes[target[8:-1]])
    return sorted(set(found))


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


# ── 1) activity_traces_spans_stats ───────────────────────────────────────────


def _gw_obs(_params: dict) -> list[dict]:
    return [
        _tool("echo", {"text": "telemetry-tool-probe"}),
        _text("可观测审计回合完成。"),
    ]


def _run_activity_traces_spans_stats(cx: lib.DesktopCtx) -> None:
    env = cx.env(
        extra_toml="[telemetry]\nenabled = true\n",
        usage_override={"prompt_tokens": 18, "completion_tokens": 9} if cx.gateway else None,
    )
    app = cx.session(env)
    sid = app.session_id
    assert sid is not None

    t1 = app.turn("请调用 echo 工具（text='telemetry-tool-probe'）并汇报。", timeout=cx.timeout())
    cx.checks.add("可观测探针回合正常结束", t1.succeeded, f"status={t1.status}")

    # 1) Traces + Spans
    traces = []
    for _ in range(40):
        traces = app.invoke("zhuye_list_traces", {"limit": 10}) or []
        if any(tr.get("sessionId") == sid and (tr.get("calls") or 0) > 0 for tr in traces):
            break
        time.sleep(0.05)
    trace_calls = app.invoke("zhuye_get_trace", {"id": sid}) if traces else []

    span_files = []
    for _ in range(40):
        span_files = app.invoke("zhuye_list_span_logs", {"days": 2}) or []
        if span_files:
            break
        time.sleep(0.05)
    spans = []
    if span_files:
        day = str(span_files[0].get("day") or "")
        for _ in range(40):
            spans = app.invoke("zhuye_read_span_log", {"day": day, "sessionId": sid}) or []
            if any(sp.get("event") == "turn.completed" for sp in spans):
                break
            time.sleep(0.05)

    cx.checks.add(
        "zhuye_list_traces / get_trace / list_span_logs / read_span_log 返回真实父子 span 链",
        any(tr.get("sessionId") == sid for tr in traces)
        and bool(trace_calls)
        and any(sp.get("event") == "turn.started" for sp in spans)
        and any(sp.get("event") == "turn.completed" for sp in spans),
        f"traces={len(traces)}, calls={len(trace_calls or [])}, spans={len(spans)}",
    )

    # 2) Activity（内存列表 / search / count / clear）+ activity.jsonl 落盘
    act_list = []
    for _ in range(40):
        act_list = app.invoke("zhuye_list_activity", {}) or []
        if any(ev.get("kind") == "turn_complete" for ev in act_list):
            break
        time.sleep(0.05)
    cnt_before = int(app.invoke("zhuye_activity_count") or 0)
    search_hits = app.invoke("zhuye_search_activity", {"query": "turn"}) or []
    app.invoke("zhuye_clear_activity")
    cnt_after = int(app.invoke("zhuye_activity_count") or 0)
    act_after = app.invoke("zhuye_list_activity", {}) or []
    audit_path = os.path.join(env.zhuye_home, "activity", "activity.jsonl")
    audit_ok = os.path.isfile(audit_path) and "turn_complete" in open(audit_path, encoding="utf-8").read()
    cx.checks.add(
        "zhuye_list/search/count/clear_activity 与磁盘 activity.jsonl 审计一致",
        any(ev.get("kind") == "turn_complete" for ev in act_list)
        and cnt_before > 0
        and isinstance(search_hits, list)
        and cnt_after == 0
        and len(act_after) == 0
        and audit_ok,
        f"cnt={cnt_before}->{cnt_after}, list_after={len(act_after)}, disk={audit_ok}",
    )

    # 3) Session stats + All model usage + Rate cards
    stats = app.invoke("zhuye_session_stats", {"id": sid})
    usage = app.invoke("zhuye_all_model_usage")
    cards = app.invoke("zhuye_model_rate_cards", {"models": ["claude-sonnet-4", "gpt-4o", "unknown-mock-xyz"]})
    cx.checks.add(
        "zhuye_session_stats / all_model_usage / model_rate_cards 字段完整",
        isinstance(stats, dict) and bool(usage) and isinstance(cards, list) and len(cards) == 3,
        f"stats_keys={list(stats.keys()) if isinstance(stats, dict) else stats}, cards={len(cards or [])}",
    )


ACTIVITY_TRACES_SPANS_STATS = lib.Scenario(
    "activity_traces_spans_stats",
    "可观测全套：activity 审计 + traces/spans 父子链 + session_stats / all_model_usage / rate_cards",
    _run_activity_traces_spans_stats,
    effort="low",
    gateway_script=_gw_obs,
)


# ── 2) remote_ssh_and_status_server ──────────────────────────────────────────

_STUB_SSH_PY = r"""#!/usr/bin/env python3
import json, os, shlex, shutil, subprocess, sys

args = sys.argv[1:]
cmd = " ".join(args)
raw_last = args[-1] if args else ""
try:
    parts = shlex.split(raw_last)
    remote_cmd = parts[0] if len(parts) == 1 else raw_last
except Exception:
    remote_cmd = raw_last.strip("'")

if "--version" in cmd:
    print("zhuye 0.1.0-stub", flush=True)
    sys.exit(0)

if "zhuye serve" in remote_cmd:
    sid = "00000000-0000-4000-8000-0000000000aa"
    resumed = "--resume" in remote_cmd
    print(json.dumps({
        "id": "init",
        "msg": {
            "type": "session_configured",
            "session_id": sid,
            "model": "remote/stub-model",
            "provider": "remote",
            "approval_policy": "auto",
            "sandbox_policy": "workspace_only",
        },
    }), flush=True)
    for line in iter(sys.stdin.readline, ""):
        line = line.strip()
        if not line:
            continue
        try:
            sub = json.loads(line)
        except Exception:
            continue
        sub_id = sub.get("id") or "r1"
        op = sub.get("op") or {}
        if op.get("type") == "user_input":
            items = op.get("items") or []
            body = " ".join(str(it.get("text") or "") for it in items if isinstance(it, dict))
            if "__DROP_NOW__" in body:
                sys.exit(255)
            tid = "11111111-1111-4000-8000-000000000001"
            uid = "22222222-2222-4000-8000-000000000002"
            tag = "RESUMED_STUB_REPLY" if resumed else "REMOTE_STUB_REPLY"
            print(json.dumps({"id": sub_id, "msg": {"type": "turn_started", "turn_id": tid, "user_message_id": uid}}), flush=True)
            print(json.dumps({"id": sub_id, "msg": {"type": "agent_message_delta", "delta": tag}}), flush=True)
            print(json.dumps({"id": sub_id, "msg": {
                "type": "turn_complete",
                "turn_id": tid,
                "status": "success",
                "usage": {"input_tokens": 10, "output_tokens": 5, "cached_tokens": 0, "cache_write_tokens": 0, "total_tokens": 15},
            }}), flush=True)
            print(json.dumps({"id": sub_id, "msg": {"type": "submission_closed"}}), flush=True)
    sys.exit(0)

if remote_cmd.strip() == "pwd" or "exec zhuye secrets set" in remote_cmd:
    if remote_cmd.strip() == "pwd":
        print(os.environ.get("ZHUYE_STUB_REMOTE_ROOT") or "/home/e2e/proj", flush=True)
    else:
        sys.stdin.read()
    sys.exit(0)

sh_bin = shutil.which("sh") or "/bin/sh"
sub_env = os.environ.copy()
sub_env.pop("ZHUYE_HOME", None)
if os.environ.get("ZHUYE_STUB_REMOTE_HOME"):
    sub_env["HOME"] = os.environ["ZHUYE_STUB_REMOTE_HOME"]
proc = subprocess.run([sh_bin, "-c", remote_cmd], env=sub_env)
sys.exit(proc.returncode)
"""


def _http_status(url: str, headers: dict[str, str] | None = None) -> tuple[int, str]:
    req = urllib.request.Request(url, headers=headers or {}, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, resp.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")


def _http_post_json(
    url: str,
    payload: dict,
    headers: dict[str, str] | None = None,
) -> tuple[int, str]:
    hdrs = {"Content-Type": "application/json", **(headers or {})}
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers=hdrs,
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, resp.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")


def _run_remote_ssh_and_status_server(cx: lib.DesktopCtx) -> None:
    import subprocess as _sp

    os.makedirs(cx.work, exist_ok=True)
    bin_dir = os.path.join(cx.work, "stub-bin")
    remote_home = os.path.join(cx.work, "remote-home")
    remote_repo = os.path.join(cx.work, "remote-repo")
    kh_path = os.path.join(cx.work, "stub-known-hosts")
    os.makedirs(bin_dir, exist_ok=True)
    os.makedirs(remote_home, exist_ok=True)
    os.makedirs(remote_repo, exist_ok=True)
    with open(os.path.join(remote_repo, "README.remote.md"), "w", encoding="utf-8") as f:
        f.write("hello remote workspace\n")
    _sp.run(["git", "-C", remote_repo, "init"], check=True, stdout=_sp.DEVNULL, stderr=_sp.DEVNULL)
    _sp.run(["git", "-C", remote_repo, "config", "user.email", "e2e@zhuye.local"], check=True)
    _sp.run(["git", "-C", remote_repo, "config", "user.name", "E2E"], check=True)
    _sp.run(["git", "-C", remote_repo, "add", "README.remote.md"], check=True)
    _sp.run(["git", "-C", remote_repo, "commit", "-m", "init"], check=True, stdout=_sp.DEVNULL, stderr=_sp.DEVNULL)

    stub_py = os.path.join(bin_dir, "stub-ssh.py")
    with open(stub_py, "w", encoding="utf-8") as f:
        f.write(_STUB_SSH_PY.lstrip("\n"))

    if os.name == "nt":
        stub_ssh = os.path.join(bin_dir, "ssh.cmd")
        with open(stub_ssh, "w", encoding="utf-8") as f:
            f.write(f'@"{sys.executable}" "{stub_py}" %*\r\n')
    else:
        stub_ssh = os.path.join(bin_dir, "ssh")
        with open(stub_ssh, "w", encoding="utf-8") as f:
            f.write(f"#!{sys.executable}\n" + _STUB_SSH_PY.split("\n", 1)[1])
        os.chmod(stub_ssh, os.stat(stub_ssh).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

        stub_ks = os.path.join(bin_dir, "ssh-keyscan")
        with open(stub_ks, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\necho '[stub.invalid]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStubGwKey0001'\n")
        os.chmod(stub_ks, os.stat(stub_ks).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

        stub_kg = os.path.join(bin_dir, "ssh-keygen")
        with open(stub_kg, "w", encoding="utf-8") as f:
            f.write(
                "#!/bin/sh\n"
                'if [ "$1" = "-F" ]; then\n'
                '  shift; entry="$1"; shift; file=""; [ "$1" = "-f" ] && file="$2"\n'
                '  grep -F "$entry" "$file" 2>/dev/null && exit 0 || exit 1\n'
                "fi\n"
                "echo '256 SHA256:StubGwFp01 [stub.invalid]:2222 (ED25519)'\n"
            )
        os.chmod(stub_kg, os.stat(stub_kg).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

    env = cx.env(
        extra_toml=(
            "\n[[model_group]]\n"
            'id = "sync-extra"\n'
            'endpoint = "openai"\n'
            'api_key = "sk-stub-extra"\n'
            'model = "gpt-4o-mini"\n'
            "credentials = []\n"
        ),
        env_extra={
            "ZHUYE_REMOTE_SSH_BIN": stub_ssh,
            "ZHUYE_REMOTE_KNOWN_HOSTS": kh_path,
            "ZHUYE_STUB_REMOTE_HOME": remote_home,
            "ZHUYE_STUB_REMOTE_ROOT": remote_repo,
        },
    )
    app = cx.session(env)

    # 先验证空白安装默认不启用扩展且不暴露远端状态，再通过本地产物安装并启用 remote-connect。
    st_before = app.invoke("zhuye_remote_connect_status") or {}
    assert not st_before.get("enabled"), f"clean install should not enable remote-connect: {st_before}"
    status_port_before = app.invoke("zhuye_status_server_state")
    # 并行场景可能占用常见端口；只把属于当前桥进程的监听算作本会话远程端口。
    listening = _listening_ports_of(app.proc.pid if app.proc else 0, (4732, 7420, 8787, 18765))
    cx.checks.add(
        "未安装 remote-connect 时扩展未启用且状态端口未监听",
        st_before.get("enabled") is False
        and status_port_before is None
        and st_before.get("sidecarRunning") is False
        and not listening,
        f"status={st_before}, status_port={status_port_before}, listening={listening}",
    )
    app.invoke("zhuye_remote_connect_install_local", {"autoEnable": True})

    # 1) Host 选项保存 + known_hosts 预检/信任 + test + connect(模型同步) + 文件/Git 代理 + --resume
    app.invoke(
        "zhuye_remote_host_save_options",
        {
            "name": "stub-box",
            "host": "stub.invalid",
            "port": 2222,
            "user": "e2e",
            "syncLocalModels": True,
            "autoUpgradeCli": False,
        },
    )
    hosts = app.invoke("zhuye_remote_hosts")
    kh_res = True
    if os.name != "nt":
        hk = app.invoke("zhuye_remote_inspect_host_key", {"name": "stub-box", "host": "stub.invalid", "port": 2222})
        fps = (hk or {}).get("fingerprints") or []
        app.invoke("zhuye_remote_trust_host_key", {"host": "stub.invalid", "port": 2222, "rawLines": [x["rawLine"] for x in fps]})
        hk2 = app.invoke("zhuye_remote_inspect_host_key", {"name": "stub-box", "host": "stub.invalid", "port": 2222})
        kh_res = isinstance(hk, dict) and hk.get("status") == "untrusted" and isinstance(hk2, dict) and hk2.get("status") == "trusted"

    ver = str(app.invoke("zhuye_remote_test", {"host": "stub.invalid", "port": 2222, "user": "e2e"}))
    sid_rem = str(app.invoke("zhuye_remote_connect", {"host": "stub-box", "cwd": remote_repo}))
    app.invoke("zhuye_remote_bind", {"sid": sid_rem})
    sessions_rem = app.invoke("zhuye_remote_sessions")

    synced_cfg = os.path.join(remote_home, ".zhuye", "config.toml")
    synced_ok = os.path.isfile(synced_cfg) and "sync-extra" in open(synced_cfg, encoding="utf-8").read()
    r_listing = app.invoke("zhuye_list_dir", {"maxDepth": 2}) or {}
    r_read = app.invoke("zhuye_read_file", {"path": "README.remote.md"}) or {}
    r_git = app.invoke("zhuye_git_status") or {}

    t_rem = app.turn("远程 stub 会话你好。", timeout=20.0)

    # 模拟意外断线（EOF 255）：保留 disconnected 会话并拒绝本地回落，再用 --resume 恢复。
    app.submit_user_input("__DROP_NOW__")
    app.wait(
        lambda e: lib.etype(e) == "error" and (e.get("msg") or {}).get("code") == "remote_ssh_disconnected",
        10.0,
        what="remote_ssh_disconnected",
    )
    retained = app.invoke("zhuye_remote_sessions") or []
    retained_ok = any(s.get("sid") == sid_rem and (not s.get("connected")) for s in retained)
    app.invoke_err("zhuye_submit", {"submission": {"id": "sub-block", "op": {"type": "user_input", "items": [{"type": "text", "text": "blocked"}], "thread_settings": {}}}})
    sid_resumed = str(app.invoke("zhuye_remote_resume", {"host": "stub-box", "sid": sid_rem, "cwd": remote_repo}))
    t_resumed = app.turn("恢复后消息。", timeout=20.0)

    app.invoke("zhuye_remote_disconnect", {"sid": sid_resumed})
    app.invoke("zhuye_remote_host_remove", {"name": "stub-box"})
    hosts_after = app.invoke("zhuye_remote_hosts")

    sub_checks = {
        "kh": kh_res,
        "host_saved": any(h.get("name") == "stub-box" for h in (hosts or [])),
        "ver": "zhuye 0.1.0-stub" in ver,
        "sid": sid_rem == "00000000-0000-4000-8000-0000000000aa",
        "fg": any(s.get("sid") == sid_rem and s.get("isForeground") for s in (sessions_rem or [])),
        "sync": synced_ok,
        "list": any(e.get("name") == "README.remote.md" for e in (r_listing.get("entries") or [])),
        "read": "hello remote workspace" in str(r_read.get("content") or ""),
        "git": bool(r_git.get("is_repo")),
        "turn": t_rem.succeeded and "REMOTE_STUB_REPLY" in t_rem.text,
        "retained": retained_ok,
        "resume_sid": sid_resumed == sid_rem,
        "resume_turn": t_resumed.succeeded and "RESUMED_STUB_REPLY" in t_resumed.text,
        "removed": not any(h.get("name") == "stub-box" for h in (hosts_after or [])),
    }
    remote_ok = all(sub_checks.values())
    cx.checks.add(
        "stub-ssh remote_* v2 全链路（known_hosts/模型同步/文件与Git代理/断线保持/--resume）通过",
        remote_ok,
        f"checks={sub_checks}, listing={r_listing}, read={r_read}",
    )

    # 2) Status Server 启动 + authToken 三态鉴权 (401/401/200) + Sidecar 入站安全边界 + 停止
    unshared_dir = os.path.join(cx.work, "unshared-secret")
    os.makedirs(unshared_dir, exist_ok=True)
    with open(os.path.join(unshared_dir, "key.txt"), "w", encoding="utf-8") as f:
        f.write("top-secret\n")
    shared_ws = env.ws
    with open(os.path.join(shared_ws, "README.local.md"), "w", encoding="utf-8") as f:
        f.write("shared local repo\n")
    _sp.run(["git", "-C", shared_ws, "init"], check=True, stdout=_sp.DEVNULL, stderr=_sp.DEVNULL)
    _sp.run(["git", "-C", shared_ws, "config", "user.email", "e2e@zhuye.local"], check=True)
    _sp.run(["git", "-C", shared_ws, "config", "user.name", "E2E"], check=True)
    _sp.run(["git", "-C", shared_ws, "add", "README.local.md"], check=True)
    _sp.run(["git", "-C", shared_ws, "commit", "-m", "init"], check=True, stdout=_sp.DEVNULL, stderr=_sp.DEVNULL)

    app.invoke(
        "zhuye_update_remote_config",
        {
            "host": "127.0.0.1",
            "port": 0,
            "autoConnect": False,
            "authToken": "DESK-SECRET-88",
            "shareWorkspaces": True,
            "trustMode": "token-only",
        },
    )
    port = int(app.invoke("zhuye_status_server_start", {"port": 0}))
    state_on = app.invoke("zhuye_status_server_state")
    code_no_tok, _ = _http_status(f"http://127.0.0.1:{port}/status")
    code_bad_tok, _ = _http_status(f"http://127.0.0.1:{port}/status", {"Authorization": "Bearer WRONG"})
    auth_hdr = {"Authorization": "Bearer DESK-SECRET-88"}
    code_ok, body_ok = _http_status(f"http://127.0.0.1:{port}/status", auth_hdr)

    # 共享工作区 HTTP/Git/Worktree 越界校验
    code_unshared_read, _ = _http_post_json(
        f"http://127.0.0.1:{port}/v1/fs/read",
        {"workspace": unshared_dir, "path": "key.txt"},
        auth_hdr,
    )
    code_unshared_git, _ = _http_post_json(
        f"http://127.0.0.1:{port}/v1/git/status",
        {"workspace": unshared_dir},
        auth_hdr,
    )
    code_shared_git, body_shared_git = _http_post_json(
        f"http://127.0.0.1:{port}/v1/git/status",
        {"workspace": shared_ws},
        auth_hdr,
    )
    code_wt_escape, _ = _http_post_json(
        f"http://127.0.0.1:{port}/v1/git/worktrees/create",
        {"workspace": shared_ws, "name": "esc", "path": "../escape-wt"},
        auth_hdr,
    )

    # N3：关闭共享工作区后 /status 与 /mobile/api/bootstrap 不得泄露路径或会话 ID。
    app.invoke(
        "zhuye_update_remote_config",
        {
            "host": "127.0.0.1",
            "port": port,
            "autoConnect": False,
            "authToken": "DESK-SECRET-88",
            "shareWorkspaces": False,
            "trustMode": "token-only",
        },
    )
    redacted_ok = False
    for _ in range(40):
        st_c, st_b = _http_status(f"http://127.0.0.1:{port}/status", auth_hdr)
        bt_c, bt_b = _http_status(f"http://127.0.0.1:{port}/mobile/api/bootstrap", auth_hdr)
        if st_c == 200 and bt_c == 200:
            st_j = json.loads(st_b)
            bt_j = json.loads(bt_b)
            if st_j.get("share_workspaces") is False:
                redacted_ok = (
                    st_j.get("workspace") == ""
                    and st_j.get("session_id") is None
                    and (bt_j.get("desktop") or {}).get("workspace") == ""
                    and (bt_j.get("desktop") or {}).get("session_id") is None
                )
                break
        time.sleep(0.05)

    # N1：same-user-auto 且无 token 时，携带 X-Forwarded-Proto 的反代 loopback 必须 403。
    app.invoke(
        "zhuye_update_remote_config",
        {
            "host": "127.0.0.1",
            "port": port,
            "autoConnect": False,
            "authToken": "",
            "shareWorkspaces": True,
            "trustMode": "same-user-auto",
        },
    )
    proxy_code = 0
    for _ in range(40):
        proxy_code, _ = _http_status(
            f"http://127.0.0.1:{port}/status",
            {"X-Forwarded-Proto": "https"},
        )
        if proxy_code == 403:
            break
        time.sleep(0.05)

    app.invoke("zhuye_status_server_stop")
    state_off = app.invoke("zhuye_status_server_state")
    shared_git_ok = code_shared_git == 200 and bool(json.loads(body_shared_git or "{}").get("is_repo"))
    cx.checks.add(
        "status_server HTTP 鉴权三态/反代 403/共享关闭脱敏/工作区与 Git 边界通过",
        port > 0
        and state_on == port
        and code_no_tok == 401
        and code_bad_tok == 401
        and code_ok == 200
        and bool(body_ok)
        and code_unshared_read == 403
        and code_unshared_git == 403
        and shared_git_ok
        and code_wt_escape == 403
        and redacted_ok
        and proxy_code == 403
        and state_off is None,
        f"port={port}, codes=({code_no_tok},{code_bad_tok},{code_ok}), "
        f"unshared=({code_unshared_read},{code_unshared_git}), git={code_shared_git}, "
        f"wt_esc={code_wt_escape}, redacted={redacted_ok}, proxy={proxy_code}, off={state_off}",
    )

    # 3) Browser 无实例安全边界检查（显式证明不走 GUI 进程也稳定可用）
    b_env = app.invoke("zhuye_browser_env")
    b_stat = app.invoke("zhuye_browser_status")
    cx.checks.add(
        "zhuye_browser_env / zhuye_browser_status 无浏览器实例边界安全返回",
        isinstance(b_env, dict)
        and isinstance(b_stat, dict)
        and b_stat.get("running") is False
        and not b_stat.get("url"),
        f"env={b_env}, stat={b_stat}, running={b_stat.get('running') if isinstance(b_stat, dict) else None}",
    )


REMOTE_SSH_STATUS_SERVER = lib.Scenario(
    "remote_ssh_and_status_server",
    "stub-ssh 远程会话路由闭环 + status_server 鉴权三态 + browser 无头边界",
    _run_remote_ssh_and_status_server,
    gateway_only=True,
    effort="low",
)


SCENARIOS = [
    ACTIVITY_TRACES_SPANS_STATS,
    REMOTE_SSH_STATUS_SERVER,
]
