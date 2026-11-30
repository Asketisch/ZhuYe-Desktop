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
    cx.checks.add("可观测探针回合正常结束", t1.completed, f"status={t1.status}")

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

_STUB_SSH_PY = """#!/usr/bin/env python3
import json, sys

args = sys.argv[1:]
cmd = " ".join(args)
if "--version" in cmd:
    print("zhuye 0.1.0-stub", flush=True)
    sys.exit(0)

sid = "00000000-0000-4000-8000-0000000000aa"
# remote handshake expects session_configured on line 1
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

for line in sys.stdin:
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
        tid = "11111111-1111-4000-8000-000000000001"
        uid = "22222222-2222-4000-8000-000000000002"
        print(json.dumps({"id": sub_id, "msg": {"type": "turn_started", "turn_id": tid, "user_message_id": uid}}), flush=True)
        print(json.dumps({"id": sub_id, "msg": {"type": "agent_message_delta", "delta": "REMOTE_STUB_REPLY"}}), flush=True)
        print(json.dumps({"id": sub_id, "msg": {
            "type": "turn_complete",
            "turn_id": tid,
            "status": "success",
            "usage": {"input_tokens": 10, "output_tokens": 5, "cached_tokens": 0, "cache_write_tokens": 0, "total_tokens": 15},
        }}), flush=True)
        print(json.dumps({"id": sub_id, "msg": {"type": "submission_closed"}}), flush=True)
"""


def _http_status(url: str, headers: dict[str, str] | None = None) -> tuple[int, str]:
    req = urllib.request.Request(url, headers=headers or {}, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, resp.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")


def _run_remote_ssh_and_status_server(cx: lib.DesktopCtx) -> None:
    os.makedirs(cx.work, exist_ok=True)
    stub_ssh = os.path.join(cx.work, "stub-ssh")
    with open(stub_ssh, "w", encoding="utf-8") as f:
        f.write(f"#!{sys.executable}\n" + _STUB_SSH_PY.split("\n", 1)[1])
    os.chmod(stub_ssh, os.stat(stub_ssh).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

    env = cx.env(env_extra={"ZHUYE_REMOTE_SSH_BIN": stub_ssh})
    app = cx.session(env)

    # 1) SSH Host CRUD + probe + connect + sessions + bind + 前台路由 submit + disconnect
    app.invoke("zhuye_remote_host_save", {"name": "stub-box", "host": "stub.invalid", "port": 2222, "user": "e2e"})
    hosts = app.invoke("zhuye_remote_hosts")
    ver = str(app.invoke("zhuye_remote_test", {"host": "stub.invalid", "port": 2222, "user": "e2e"}))
    sid_rem = str(app.invoke("zhuye_remote_connect", {"host": "stub-box", "cwd": "/home/e2e/proj"}))
    app.invoke("zhuye_remote_bind", {"sid": sid_rem})
    sessions_rem = app.invoke("zhuye_remote_sessions")

    t_rem = app.turn("远程 stub 会话你好。", timeout=20.0)
    app.invoke("zhuye_remote_disconnect", {"sid": sid_rem})
    app.invoke("zhuye_remote_host_remove", {"name": "stub-box"})
    hosts_after = app.invoke("zhuye_remote_hosts")

    remote_ok = (
        any(h.get("name") == "stub-box" for h in (hosts or []))
        and "zhuye 0.1.0-stub" in ver
        and sid_rem == "00000000-0000-4000-8000-0000000000aa"
        and any(s.get("sid") == sid_rem and s.get("isForeground") for s in (sessions_rem or []))
        and t_rem.completed
        and "REMOTE_STUB_REPLY" in t_rem.text
        and not any(h.get("name") == "stub-box" for h in (hosts_after or []))
    )
    cx.checks.add(
        "stub-ssh remote_* 全链路（host CRUD/test/connect/bind/submit/disconnect）通过",
        remote_ok,
        f"ver={ver!r}, sid={sid_rem}, text={t_rem.text!r}",
    )

    # 2) Status Server 启动 + authToken 三态鉴权 (401/401/200) + 停止
    app.invoke(
        "zhuye_update_remote_config",
        {"host": "127.0.0.1", "port": 0, "autoConnect": False, "authToken": "DESK-SECRET-88"},
    )
    port = int(app.invoke("zhuye_status_server_start", {"port": 0}))
    state_on = app.invoke("zhuye_status_server_state")
    code_no_tok, _ = _http_status(f"http://127.0.0.1:{port}/status")
    code_bad_tok, _ = _http_status(f"http://127.0.0.1:{port}/status", {"Authorization": "Bearer WRONG"})
    code_ok, body_ok = _http_status(f"http://127.0.0.1:{port}/status", {"Authorization": "Bearer DESK-SECRET-88"})
    app.invoke("zhuye_status_server_stop")
    state_off = app.invoke("zhuye_status_server_state")
    cx.checks.add(
        "status_server HTTP 401/401/200 鉴权与 start/state/stop 生命周期通过",
        port > 0
        and state_on == port
        and code_no_tok == 401
        and code_bad_tok == 401
        and code_ok == 200
        and bool(body_ok)
        and state_off is None,
        f"port={port}, codes=({code_no_tok},{code_bad_tok},{code_ok}), off={state_off}",
    )

    # 3) Browser 无实例安全边界检查（显式证明不走 GUI 进程也稳定可用）
    b_env = app.invoke("zhuye_browser_env")
    b_stat = app.invoke("zhuye_browser_status")
    cx.checks.add(
        "zhuye_browser_env / zhuye_browser_status 无浏览器实例边界安全返回",
        isinstance(b_env, dict) and isinstance(b_stat, dict),
        f"env={b_env}, stat={b_stat}",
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
