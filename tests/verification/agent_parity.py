#!/usr/bin/env python3
"""同版跨端比对：同一候选引擎的 serve 与桌面桥按同一脚本任务独立判定后比较语义。

每个旅程每端在独立子进程中运行，先由本端独立验收判据判定，再在归一化投影上
定位首个分歧动作。两端都错同样阻断，未接入的旅程显式登记为待验证缺口。
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from typing import Any

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]

sys.path.insert(0, str(HERE))
import agent_build as build  # noqa: E402
from agent_build import InfraError, digest, isolated, require, run, write_json  # noqa: E402
import desktop_build  # noqa: E402

PARITY_JOURNEYS = ("J02", "J03", "J04", "J05", "J07", "J08", "J09")
EXIT = {"pass": 0, "divergence": 1, "infra_error": 2, "pending": 2}
UUID_RE = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")


def _write_file(ws: Path, rel: str, content: str) -> None:
    target = Path(ws) / rel
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(content, encoding="utf-8")


def _setup_j02(ws: Path) -> None:
    _write_file(ws, "target.txt", "version=old\n")


JOURNEY_SPECS: dict[str, dict[str, Any]] = {
    "J02": {
        "title": "代码修复：先读后写，再读回并独立验证文件",
        "turns": ["把 target.txt 改为 version=new 并读回确认，然后回复完成。"],
        # 先读后改是两端共同的前置约定（read_before_edit 钩子），写入必须在读之后。
        "script": [
            {"type": "tool_call", "name": "read", "args": {"path": "target.txt"}},
            {"type": "tool_call", "name": "write",
             "args": {"path": "target.txt", "content": "version=new\n"}},
            {"type": "tool_call", "name": "read", "args": {"path": "target.txt"}},
            {"type": "text", "text": "修复完成"},
        ],
        "setup": _setup_j02,
        "thread_settings": None,
        "approval": None,
        "expected_requests": 4,
    },
    "J03": {
        "title": "审批拒绝：拒绝写入后零副作用且回合继续收尾",
        "turns": ["尝试写入 denied.txt。"],
        "script": [
            {"type": "tool_call", "name": "write",
             "args": {"path": "denied.txt", "content": "should-not-exist\n"}},
            {"type": "text", "text": "已按拒绝处理"},
        ],
        "setup": None,
        "thread_settings": {"approval_policy": "prompt"},
        "approval": "deny",
        "deny_reason": "用户拒绝更改",
        "expected_requests": 2,
    },
    "J09": {
        "title": "重启恢复：跨进程续聊保留真实历史并新增记录",
        "turns": ["remember OLD-741", "recall the code"],
        "script": [
            {"type": "text", "text": "stored CHECK-653"},
            {"type": "text", "text": "NEW-442"},
        ],
        "setup": None,
        "thread_settings": None,
        "approval": None,
        "expected_requests": 2,
    },
}

PENDING_JOURNEYS = {
    "J04": "Plan 修订共同子集尚未接入同版脚本任务",
    "J05": "Goal 续作与队列共同子集尚未接入同版脚本任务",
    "J07": "子代理派工与审批冒泡共同子集尚未接入同版脚本任务",
    "J08": "流中断重试共同子集尚未接入同版脚本任务",
}


# ── 归一化与比较 ──────────────────────────────────────────────────────────


def _content_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "".join(str(part.get("text", "")) for part in content
                       if isinstance(part, dict) and part.get("type") in ("text", "input_text"))
    return "" if content is None else json.dumps(content, ensure_ascii=False)


def normalize_text(value: str, ws: Any, work: Any) -> str:
    value = re.sub(r"<system-reminder>.*?</system-reminder>", "<REMINDER>", value, flags=re.S)
    for path, tag in ((str(ws), "<WS>"), (str(work), "<WORK>")):
        if path and path not in set(("<WS>", "<WORK>")):
            value = value.replace(path, tag)
    return UUID_RE.sub("<UUID>", value)


def normalize_request(request: dict, ws: Any, work: Any) -> dict:
    roles, tool_calls, assistant_texts, users = [], [], [], []
    tool_results = 0
    for message in request.get("messages") or []:
        if not isinstance(message, dict):
            continue
        role = message.get("role")
        roles.append(role)
        if role == "assistant":
            text = _content_text(message.get("content"))
            if text:
                assistant_texts.append(normalize_text(text, ws, work))
            for call in message.get("tool_calls") or []:
                func = call.get("function") if isinstance(call, dict) else {}
                tool_calls.append((func or {}).get("name"))
        elif role == "tool":
            tool_results += 1
        elif role == "user":
            # 桌面端会在真实用户输入尾部追加环境提醒块，属端侧注入，按统一标记剔除。
            text = normalize_text(_content_text(message.get("content")), ws, work)
            users.append(re.sub(r"\s*<REMINDER>\s*$", "", text))
    return {"roles": roles, "tool_calls": tool_calls, "assistant_texts": assistant_texts,
            "users": users, "tool_results": tool_results}


def normalize_events(events: list) -> dict:
    turns, tools, approvals_events, errors = [], [], [], []
    tool_index: dict[tuple, int] = {}
    text_buf: list[str] = []
    for event in events:
        if not isinstance(event, dict):
            continue
        msg = event.get("msg") if isinstance(event.get("msg"), dict) else {}
        kind = msg.get("type")
        ident = event.get("id")
        if kind == "turn_complete":
            turns.append({"type": "turn_complete", "status": msg.get("status"),
                          "pending": bool(msg.get("has_pending_continuation")),
                          "text": "".join(text_buf)})
            text_buf = []
        elif kind == "turn_aborted":
            reason = msg.get("reason")
            turns.append({"type": "turn_aborted",
                          "reason": reason.get("type") if isinstance(reason, dict) else reason,
                          "code": reason.get("code") if isinstance(reason, dict) else None,
                          "text": "".join(text_buf)})
            text_buf = []
        elif kind == "agent_message_delta" and isinstance(msg.get("delta"), str):
            text_buf.append(msg["delta"])
        elif kind == "tool_call_begin":
            key = (ident, msg.get("call_id"))
            tool_index[key] = len(tools)
            tools.append({"name": msg.get("tool_name"), "is_error": None})
        elif kind == "tool_call_end":
            key = (ident, msg.get("call_id"))
            index = tool_index.pop(key, None)
            if index is not None:
                tools[index]["is_error"] = msg.get("is_error")
        elif kind == "approval_request":
            spec = msg.get("kind") or {}
            approvals_events.append({"tool": spec.get("tool_name"), "type": spec.get("type")})
        elif kind in ("error", "stream_error"):
            errors.append({"kind": kind, "code": msg.get("code")})
    return {"turns": turns, "tools": tools, "approvals_events": approvals_events,
            "errors": errors, "text": "".join(turn.get("text", "") for turn in turns)}


def normalize_rollout(records: list) -> dict:
    types, messages = [], []
    turns = set()
    for record in records:
        if not isinstance(record, dict):
            continue
        kind = record.get("type")
        types.append(kind)
        if kind == "message":
            # 桌面端在用户消息尾部追加环境提醒块，属端侧注入，不计入两端消息结构对比。
            blocks = [block.get("type") for block in (record.get("content") or [])
                      if isinstance(block, dict)
                      and not str(block.get("text") or "").startswith("<system-reminder>")]
            messages.append({"role": record.get("role"), "blocks": blocks})
            if record.get("turn_id"):
                turns.add(str(record["turn_id"]))
    # 桌面端会先落一条待处理交互请求再落裁决结果；服务端只落结果。
    # 成对出现的「请求 + 裁决」按同一语义归一，单独出现的请求仍会被比对发现。
    collapsed: list[str] = []
    for index, kind in enumerate(types):
        if (kind == "interaction_request" and index + 1 < len(types)
                and types[index + 1] == "interaction_resolution"):
            continue
        collapsed.append(kind)
    return {"types": collapsed, "messages": messages, "message_turn_count": len(turns)}


def snapshot_files(ws: Any) -> dict[str, str]:
    files: dict[str, str] = {}
    root = Path(ws)
    if not root.is_dir():
        return files
    for path in sorted(root.rglob("*")):
        if not path.is_file() or path.is_symlink():
            continue
        rel = path.relative_to(root).as_posix()
        if any(part.startswith(".") for part in rel.split("/")) or path.stat().st_size > 200_000:
            continue
        # 上游 serve 夹具把自身 stdout/stderr 日志落在工作区，属于夹具产物而非任务副作用。
        if rel.startswith("serve-") and rel.endswith((".jsonl", ".stderr")):
            continue
        try:
            files[rel] = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            files[rel] = "<binary>"
    return files


def build_projection(journey: str, *, events: list, requests: list, rollout: list,
                     files: dict, ws: Any, work: Any, approvals: list) -> dict:
    normalized = normalize_events(events)
    return {
        "journey": journey,
        "turns": normalized["turns"],
        "tools": normalized["tools"],
        "approvals": approvals,
        "approvals_events": normalized["approvals_events"],
        "errors": normalized["errors"],
        "text": normalized["text"],
        "files": files,
        "requests": [normalize_request(item, ws, work) for item in requests if isinstance(item, dict)],
        "rollout": normalize_rollout(rollout),
    }


def evaluate_oracle(journey: str, projection: dict) -> list[str]:
    failures: list[str] = []

    def check(ok: bool, message: str) -> None:
        if not ok:
            failures.append(message)

    turns = projection.get("turns") or []
    requests = projection.get("requests") or []
    tools = projection.get("tools") or []
    approvals = projection.get("approvals") or []
    files = projection.get("files") or {}
    errors = projection.get("errors") or []
    rollout = projection.get("rollout") or {}
    check(errors == [], f"不应出现错误事件: {errors}")
    if journey == "J02":
        check(len(turns) == 1 and turns[0].get("type") == "turn_complete"
              and turns[0].get("status") == "success" and not turns[0].get("pending"),
              f"终态应为单次成功 turn_complete: {turns}")
        check(tools == [{"name": "read", "is_error": False}, {"name": "write", "is_error": False},
                        {"name": "read", "is_error": False}],
              f"工具序列或执行结果不符: {tools}")
        check(approvals == [] and projection.get("approvals_events") == [], "默认档不应弹审批")
        check(files == {"target.txt": "version=new\n"}, f"最终文件内容不符: {files}")
        check(bool(turns) and turns[0].get("text") == "修复完成", f"最终回复文本不符: {turns}")
        check(len(requests) == 4, f"模型请求次数应为 4，实为 {len(requests)}")
        if len(requests) == 4:
            check(any("target.txt" in text for text in requests[0]["users"]), "首请求缺少用户任务")
            check(requests[0]["tool_calls"] == [] and requests[0]["tool_results"] == 0,
                  "首请求不应包含历史工具")
            check(requests[1]["tool_calls"] == ["read"] and requests[1]["tool_results"] == 1,
                  f"第二请求未携带读取回执: {requests[1]}")
            check(requests[2]["tool_calls"] == ["read", "write"] and requests[2]["tool_results"] == 2,
                  f"第三请求未携带读写回执: {requests[2]}")
            check(requests[3]["tool_calls"] == ["read", "write", "read"] and requests[3]["tool_results"] == 3,
                  f"第四请求未携带三次工具回执: {requests[3]}")
    elif journey == "J03":
        check(len(turns) == 1 and turns[0].get("type") == "turn_complete"
              and turns[0].get("status") == "success", f"拒绝后仍应正常收尾: {turns}")
        check(tools == [{"name": "write", "is_error": True}], f"拒绝后写入应为错误回执: {tools}")
        check(approvals == [{"tool": "write", "decision": "deny"}], f"审批决定不符: {approvals}")
        check(len(projection.get("approvals_events") or []) == 1, "应恰出现一次写审批请求")
        check(files == {}, f"拒绝后不得产生文件副作用: {files}")
        check(bool(turns) and turns[0].get("text") == "已按拒绝处理", f"拒绝后回复文本不符: {turns}")
        check(len(requests) == 2, f"模型请求次数应为 2，实为 {len(requests)}")
        if len(requests) == 2:
            check(requests[0]["tool_calls"] == [], "首请求不应包含历史工具")
            check(requests[1]["tool_calls"] == ["write"] and requests[1]["tool_results"] == 1,
                  f"第二请求未携带拒绝回执: {requests[1]}")
    elif journey == "J09":
        check(len(turns) == 2 and all(turn.get("type") == "turn_complete"
              and turn.get("status") == "success" for turn in turns), f"两次回合都应成功: {turns}")
        check([turn.get("text") for turn in turns] == ["stored CHECK-653", "NEW-442"],
              f"两次回复文本不符: {turns}")
        check(tools == [] and approvals == [], "J09 不应出现工具或审批")
        check(files == {}, f"J09 不应产生文件副作用: {files}")
        check(len(requests) == 2, f"模型请求次数应为 2，实为 {len(requests)}")
        if len(requests) == 2:
            check(any("remember OLD-741" in text for text in requests[0]["users"]),
                  "首请求缺少首轮标识")
            users = requests[1]["users"]
            first = next((i for i, text in enumerate(users) if "remember OLD-741" in text), -1)
            second = next((i for i, text in enumerate(users) if "recall the code" in text), -1)
            check(first >= 0 and second > first, f"第二请求缺少按序历史用户输入: {users}")
            check(any("stored CHECK-653" in text for text in requests[1]["assistant_texts"]),
                  "第二请求缺少旧版助手回复历史")
        check(rollout.get("types", []).count("input_disposition") >= 2,
              f"rollout 应至少两条输入落盘记录: {rollout.get('types')}")
        check(rollout.get("message_turn_count", 0) >= 2, "新增记录应覆盖两轮不同 turn_id")
    else:
        failures.append(f"未实现的旅程 {journey}")
    return failures


def first_difference(left: Any, right: Any, path: str = "projection"):
    if type(left) is not type(right):
        return path, left, right
    if isinstance(left, dict):
        for key in sorted(set(left) | set(right)):
            if key not in left or key not in right:
                return f"{path}.{key}", left.get(key), right.get(key)
            found = first_difference(left[key], right[key], f"{path}.{key}")
            if found:
                return found
        return None
    if isinstance(left, list):
        for index in range(min(len(left), len(right))):
            found = first_difference(left[index], right[index], f"{path}[{index}]")
            if found:
                return found
        if len(left) != len(right):
            return f"{path}.len", len(left), len(right)
        return None
    return None if left == right else (path, left, right)


def compare_sides(serve: dict, desktop: dict) -> list[str]:
    divergences: list[str] = []
    for label, data in (("serve", serve), ("desktop", desktop)):
        if not data.get("passed") or data.get("verdict") != "pass":
            divergences.append(f"{label} 独立判定失败: {data.get('failures')}")
    if divergences:
        return divergences
    difference = first_difference(serve.get("projection", {}), desktop.get("projection", {}))
    if difference:
        path, left, right = difference
        divergences.append(f"首处分歧 {path}: serve={left!r} desktop={right!r}")
    return divergences


def journey_verdict(serve: dict | None, desktop: dict | None, divergences: list[str]) -> str:
    if any(d.get("verdict") == "infra_error" for d in (serve, desktop) if d):
        return "infra_error"
    return "divergence" if divergences else "pass"


# ── 子进程：两端独立执行 ───────────────────────────────────────────────────


def _result(journey: str, side: str, projection: dict, failures: list[str],
            evidence: dict) -> dict:
    return {"journey": journey, "side": side, "verdict": "pass" if not failures else "divergence",
            "passed": not failures, "failures": failures, "projection": projection,
            "evidence": evidence}


def _serve_child(args) -> dict:
    material = Path(args.material)
    sys.path.insert(0, str(material / "tests/functional"))
    import gateway as gateway_mod  # noqa: PLC0415
    import wire  # noqa: PLC0415
    wire.ZHUYE_BIN = build.executable(material / "target", "zhuye")
    spec = JOURNEY_SPECS[args.journey]
    work = Path(args.work)
    work.mkdir(parents=True, exist_ok=True)
    home, ws = work / "home", work / "ws"
    (home / ".zhuye").mkdir(parents=True, exist_ok=True)
    ws.mkdir(parents=True, exist_ok=True)
    if spec.get("setup"):
        spec["setup"](ws)
    gateway = gateway_mod.ScriptedGateway(dialect="openai", script=spec["script"])
    try:
        (home / ".zhuye/config.toml").write_text(
            "[hooks]\nenabled=[]\n[[model_group]]\nid=\"e2e\"\nendpoint=\"openai\"\n"
            f"api_key=\"\"\nbase_url=\"{gateway.base_url}\"\n\n[active]\ngroup=\"e2e\"\n",
            encoding="utf-8")
        box = wire.Sandbox(home, ws)
        env = {"ZHUYE_MODEL": "e2e/stub-1", "ZHUYE_MODELS_DEV_REFRESH": "0", "ZHUYE_APPROVALS": "1"}
        events: list = []
        approval_log: list = []
        decision = spec.get("approval")
        if args.journey == "J09":
            with wire.ServeSession(box, env=env, timeout=40) as first:
                first.wait_global(lambda e: e.get("msg", {}).get("type") == "session_configured")
                events.extend(first.submit(
                    {"type": "user_input", "items": [{"type": "text", "text": spec["turns"][0]}]},
                    timeout=40))
                wire.wait_rollout_record_type(home, "input_disposition", min_count=1, timeout=40)
                tid = wire.rollout_thread_id(home)
            with wire.ServeSession(box, args=["--resume", tid], env=env, timeout=40) as second:
                configured = second.wait_global(
                    lambda e: e.get("msg", {}).get("type") == "session_configured")
                if configured.get("msg", {}).get("session_id") != tid:
                    raise AssertionError("resume 未绑定原会话")
                events.extend(second.submit(
                    {"type": "user_input", "items": [{"type": "text", "text": spec["turns"][1]}]},
                    timeout=40))
                wire.wait_rollout_record_type(home, "input_disposition", min_count=2, timeout=40)
        else:
            with wire.ServeSession(box, env=env, timeout=40) as session:
                session.wait_global(lambda e: e.get("msg", {}).get("type") == "session_configured")
                op: dict[str, Any] = {"type": "user_input",
                                      "items": [{"type": "text", "text": spec["turns"][0]}]}
                if spec.get("thread_settings"):
                    op["thread_settings"] = spec["thread_settings"]
                answered: set[str] = set()

                def on_event(event: dict) -> None:
                    msg = event.get("msg") or {}
                    if msg.get("type") == "approval_request" and msg.get("request_id") not in answered:
                        request_id = msg["request_id"]
                        answered.add(request_id)
                        approval_log.append(msg)
                        session.send({"type": "tool_approval", "id": request_id,
                                      "decision": {"deny": {"reason": spec.get("deny_reason", "用户拒绝更改")}}})

                submission = session.send(op)
                events = session.collect(submission, timeout=40, on_event=on_event)
        records = wire.rollout_records(home)
        files = snapshot_files(ws)
        approvals = [{"tool": (msg.get("kind") or {}).get("tool_name"),
                      "decision": decision or "deny"} for msg in approval_log]
        projection = build_projection(args.journey, events=events, requests=gateway.requests,
                                      rollout=records, files=files, ws=ws, work=work,
                                      approvals=approvals)
        failures = evaluate_oracle(args.journey, projection)
        if len(gateway.requests) != spec["expected_requests"]:
            failures.append(f"脚本请求次数不符: 期望 {spec['expected_requests']} 实得 {len(gateway.requests)}")
        return _result(args.journey, "serve", projection, failures,
                       {"events": events, "requests": gateway.requests, "rollout": records,
                        "files": files})
    finally:
        gateway.close()


def _desktop_child(args) -> dict:
    sys.path.insert(0, str(ROOT / "tests/live"))
    sys.path.insert(0, str(ROOT / "zhuye-agent/tests/functional"))
    import desktop_e2e_lib as lib  # noqa: PLC0415
    spec = JOURNEY_SPECS[args.journey]
    work = Path(args.work)
    work.mkdir(parents=True, exist_ok=True)
    cfg = lib.load_config(str(ROOT / "tests/live/desktop_e2e.example.toml"), env={})
    scenario = lib.Scenario(args.journey, spec["title"], lambda cx: None, effort="low")
    cx = lib.DesktopCtx(scenario, cfg, {"phase_timeout": 40}, str(work), str(args.bridge), gateway=True)
    approval_log: list = []
    try:
        env = cx.env(script_override=spec["script"],
                     gateway_expected_requests=spec["expected_requests"],
                     setup=spec.get("setup"))
        events: list = []
        sid = ""
        if args.journey == "J09":
            app1 = cx.app(env, label="turn1", open_session=True, set_effort=False)
            sid = str(app1.session_id or "")
            app1.turn(spec["turns"][0], timeout=40)
            events.extend(evt for source, evt in app1.scoped if source == sid or source is None)
            app1.close()
            app2 = cx.app(env, label="turn2", resume=sid, open_session=True, set_effort=False)
            app2.turn(spec["turns"][1], timeout=40)
            events.extend(evt for source, evt in app2.scoped if source == sid or source is None)
            app2.close()
        else:
            app = cx.app(env, label="main", open_session=True, set_effort=False)
            sid = str(app.session_id or "")
            respond = None
            if spec.get("approval") == "deny":
                respond = [lib.on_approval("deny", spec.get("deny_reason", "用户拒绝更改"), approval_log)]
            app.turn(spec["turns"][0], thread_settings=spec.get("thread_settings"),
                     timeout=40, respond=respond)
            events.extend(evt for source, evt in app.scoped if source == sid or source is None)
            app.close()
        records = env.rollout_records(sid) if sid else []
        requests = list(env.gateway.requests) if env.gateway else []
        files = snapshot_files(env.ws)
        cx.close_all()
        failures: list[str] = []
        for item in cx.checks.items:
            if item.get("status") != "pass":
                failures.append(f"桌面夹具检查未通过: {item.get('name')}")
        approvals = [{"tool": (msg.get("kind") or {}).get("tool_name"), "decision": "deny"}
                     for msg in approval_log]
        projection = build_projection(args.journey, events=events, requests=requests,
                                      rollout=records, files=files, ws=env.ws, work=work,
                                      approvals=approvals)
        failures.extend(evaluate_oracle(args.journey, projection))
        if len(requests) != spec["expected_requests"]:
            failures.append(f"脚本请求次数不符: 期望 {spec['expected_requests']} 实得 {len(requests)}")
        return _result(args.journey, "desktop", projection, failures,
                       {"events": events, "requests": requests, "rollout": records,
                        "files": files, "checks": cx.checks.items})
    finally:
        try:
            cx.close_all()
        except Exception:
            pass


def _side_main(args) -> int:
    path = Path(args.out)
    try:
        data = _serve_child(args) if args.side == "serve" else _desktop_child(args)
    except (OSError, FileNotFoundError) as exc:
        data = {"journey": args.journey, "side": args.side, "verdict": "infra_error",
                "passed": False, "failures": [f"{type(exc).__name__}: {str(exc)[:160]}"],
                "projection": {}, "evidence": {}}
        code = EXIT["infra_error"]
    except (AssertionError, Exception) as exc:  # noqa: BLE001 任何行为异常都必须落盘为阻断
        data = {"journey": args.journey, "side": args.side, "verdict": "divergence",
                "passed": False, "failures": [f"{type(exc).__name__}: {str(exc)[:200]}"],
                "projection": {}, "evidence": {}}
        code = EXIT["divergence"]
    write_json(path, data)
    return code


# ── 父进程：身份校验、调度与比较 ──────────────────────────────────────────


def submodule_snapshot() -> dict:
    base = {**os.environ, "GIT_OPTIONAL_LOCKS": "0", "GIT_NO_LAZY_FETCH": "1"}

    def call(*argv):
        result = run(["git", "--no-replace-objects", "--no-optional-locks", *argv],
                     cwd=ROOT, env=base, timeout=30)
        require(result.returncode == 0, "缺少本地 Git 提交或对象")
        return result.stdout.decode().strip()

    return {"parent": call("rev-parse", "HEAD"), "gitlink": call("rev-parse", "HEAD:zhuye-agent"),
            "submodule": call("-C", "zhuye-agent", "rev-parse", "HEAD"),
            "dirty": call("-C", "zhuye-agent", "status", "--porcelain")}


def check_material_identity(manifest: dict, parent_sha: str, agent_sha: str) -> list[str]:
    problems: list[str] = []
    identity = manifest.get("identity") or {}
    if identity.get("revision") != parent_sha:
        problems.append("桌面桥父仓提交与待测提交不一致")
    if identity.get("gitlink") != agent_sha:
        problems.append("桌面桥链接的引擎提交与 CLI 构建提交不一致")
    if not manifest.get("binaries"):
        problems.append("桌面桥物料清单缺少二进制摘要")
    return problems


def target_output(args) -> Path:
    path = Path(args.output) if args.output else build.TARGET / "agent-verification" / "results" / "parity"
    resolved = path.resolve()
    allowed = (build.TARGET.resolve(), (ROOT / ".test-results").resolve())
    require(any(resolved == root or root in resolved.parents for root in allowed),
            "输出目录必须位于父仓 target/ 或 .test-results/")
    return resolved


def _desktop_material(no_build: bool) -> tuple[dict, dict]:
    manifest_path = desktop_build.TARGET / "gateway.json"
    try:
        env = desktop_build.verify("gateway")
        return env, json.loads(manifest_path.read_text(encoding="utf-8"))
    except (ValueError, OSError, KeyError):
        require(not no_build, "桌面桥物料清单缺失或与当前源码不符（--no-build 拒绝重建）")
    desktop_build.build("gateway")
    env = desktop_build.verify("gateway")
    return env, json.loads(manifest_path.read_text(encoding="utf-8"))


def _spawn_side(args, side: str, journey: str, mat_src: Path, bridge: Path, work: Path,
                output: Path, env: dict, timeout: int) -> dict:
    side_work = work / "parity" / journey / side
    side_work.mkdir(parents=True, exist_ok=True)
    out_path = output / journey / f"{side}.json"
    out_path.parent.mkdir(parents=True, exist_ok=True)
    command = [sys.executable, "-B", str(Path(__file__).resolve()), "__side__",
               "--side", side, "--journey", journey, "--material", str(mat_src),
               "--work", str(side_work), "--out", str(out_path)]
    if side == "desktop":
        command += ["--bridge", str(bridge)]
    try:
        result = run(command, cwd=ROOT, env=env, timeout=timeout)
    except subprocess.TimeoutExpired:
        return {"journey": journey, "side": side, "verdict": "infra_error",
                "passed": False, "failures": ["子进程超时"], "projection": {}, "evidence": {}}
    if not out_path.is_file() or out_path.is_symlink():
        return {"journey": journey, "side": side, "verdict": "infra_error",
                "passed": False, "failures": [f"缺少独立结果，退出码 {result.returncode}"],
                "projection": {}, "evidence": {}}
    try:
        data = json.loads(out_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {"journey": journey, "side": side, "verdict": "infra_error",
                "passed": False, "failures": [f"结果不可解析，退出码 {result.returncode}"],
                "projection": {}, "evidence": {}}
    if result.returncode not in (0, 1, 2):
        return {"journey": journey, "side": side, "verdict": "infra_error",
                "passed": False, "failures": [f"子进程退出码异常 {result.returncode}"],
                "projection": {}, "evidence": {}}
    return data


def run_parity(args) -> int:
    before = submodule_snapshot()
    output = target_output(args)
    output.mkdir(parents=True, exist_ok=True)
    selected = list(PARITY_JOURNEYS) if not args.only else [item.strip() for item in args.only.split(",") if item.strip()]
    require(selected and len(selected) == len(set(selected)), "旅程筛选为空或重复")
    require(not set(selected) - set(PARITY_JOURNEYS), "旅程筛选包含未知编号")
    desktop_env, manifest = _desktop_material(args.no_build)
    bridge = Path(desktop_env["ZHUYE_DESKTOP_IPC_BIN"])
    require(bridge.is_file() and os.access(bridge, os.X_OK), "桌面桥不可执行")
    with build.workspace() as work:
        env_base = isolated(work)
        ref = build.revision(args.ref, env_base)
        material = build.prepare(work, ref, args.no_build)
        identity_problems = check_material_identity(manifest, ref[0], ref[1])
        if identity_problems:
            raise InfraError("；".join(identity_problems))
        results = []
        for journey in selected:
            print(f"同版比对 {journey}", flush=True)
            if journey not in JOURNEY_SPECS:
                results.append({"id": journey, "verdict": "pending",
                                "detail": PENDING_JOURNEYS.get(journey, "尚未接入")})
                continue
            sides = {}
            for side in ("serve", "desktop"):
                proc_root = work / "parity" / journey / f"{side}-proc"
                sides[side] = _spawn_side(args, side, journey, material.src, bridge,
                                          work, output, isolated(proc_root), args.timeout)
            serve, desktop = sides["serve"], sides["desktop"]
            divergences = compare_sides(serve, desktop)
            verdict = journey_verdict(serve, desktop, divergences)
            entry = {"id": journey, "verdict": verdict,
                     "serve_passed": bool(serve.get("passed")),
                     "desktop_passed": bool(desktop.get("passed")),
                     "divergences": divergences}
            if divergences:
                entry["first_divergence"] = divergences[0]
                entry["evidence"] = {side: f"{journey}/{side}.json" for side in ("serve", "desktop")}
            results.append(entry)
        after = submodule_snapshot()
        require(after == before, "上游子模块或父仓状态在验证期间发生变化")
        verdicts = {row["verdict"] for row in results}
        if "divergence" in verdicts:
            overall = "divergence"
        elif "infra_error" in verdicts or "pending" in verdicts:
            overall = "pending" if "pending" in verdicts and "infra_error" not in verdicts else "infra_error"
        else:
            overall = "pass"
        report = {
            "suite": "parity", "verdict": overall, "selected": selected,
            "parent_sha": ref[0], "agent_sha": ref[1],
            "cli_sha256": digest(material.binary), "bridge_sha256": digest(bridge),
            "bridge_identity": manifest.get("identity"),
            "engine_features": material.info.get("features"),
            "bridge_features": manifest.get("engine_features"),
            "results": results,
        }
        write_json(output / "report.json", report)
        print(json.dumps({"suite": "parity", "verdict": overall,
                          "results": [{"id": row["id"], "verdict": row["verdict"]} for row in results]},
                         ensure_ascii=False))
        return EXIT.get(overall, 2)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ref", default="HEAD")
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--output", default=None)
    parser.add_argument("--only", default=None, help="逗号分隔的旅程编号，用于局部试跑")
    parser.add_argument("--timeout", type=int, default=240)
    parser.add_argument("__side__", nargs="?", default=None)
    parser.add_argument("--side", default=None)
    parser.add_argument("--journey", default=None)
    parser.add_argument("--material", default=None)
    parser.add_argument("--bridge", default=None)
    parser.add_argument("--work", default=None)
    parser.add_argument("--out", default=None)
    args = parser.parse_args(argv)
    if args.__side__ == "__side__":
        return _side_main(args)
    try:
        return run_parity(args)
    except InfraError as exc:
        print(f"未验证或基础设施错误：{exc}", file=sys.stderr)
        return EXIT["infra_error"]
    except AssertionError as exc:
        print(f"验证失败：{exc}", file=sys.stderr)
        return EXIT["divergence"]


if __name__ == "__main__":
    sys.exit(main())
