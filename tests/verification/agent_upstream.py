#!/usr/bin/env python3
"""离线运行父仓锁定的上游功能层、网关和升级差分，保留原生证据。"""

from __future__ import annotations

import argparse
from collections import Counter
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from unittest import mock
import xml.etree.ElementTree as ET

import agent_build as build
from agent_build import InfraError, ROOT, digest, isolated, require, run, write_json

DIFF_IDS = {"bash_readonly_gate", "bash_redirect", "write_default_mode", "crash_resume", "tool_error_recovery"}
PARITY_IDS = ("J02", "J03", "J04", "J05", "J07", "J08", "J09")
EXIT = {"pass": 0, "divergence": 1, "infra_error": 2}


def check(ok, reason: str) -> None:
    if not ok:
        raise AssertionError(reason)


def load(path: Path):
    require(path.is_file() and not path.is_symlink(), "缺少本次执行的独立回执")
    return json.loads(path.read_text(encoding="utf-8"))


def entry(name, verdict="pass", **fields):
    return {"id": name, "verdict": verdict, **fields}


def aggregate(rows):
    """与上游差分汇总同口径：分歧优先于基础设施错误，均无才算通过。"""
    verdicts = {row.get("verdict") for row in rows}
    if "divergence" in verdicts:
        return "divergence"
    if "infra_error" in verdicts:
        return "infra_error"
    return "pass"


def upstream_modules(mat):
    """按导出副本加载上游功能层设施与差分器，避免混用父仓或其它版本模块。"""
    for folder in (mat.src / "tests/functional", mat.src / "tests/verification"):
        item = str(folder)
        require(folder.is_dir(), "上游测试模块目录缺失")
        if item not in sys.path:
            sys.path.insert(0, item)
    import wire  # noqa: PLC0415
    import gateway  # noqa: PLC0415
    import differential  # noqa: PLC0415
    require(Path(wire.__file__).resolve().is_relative_to(mat.src.resolve())
            and Path(differential.__file__).resolve().is_relative_to(mat.src.resolve()),
            "上游模块来源与候选导出副本不一致")
    return wire, gateway, differential


def read_junit(path: Path, suite: str) -> dict:
    root = ET.parse(path).getroot()
    cases = root.findall(".//testcase")
    expected = 583 if suite == "functional" else 16
    require(len(cases) == expected, f"{suite} 需要完整执行 {expected} 条")
    seen, skipped, failed = set(), [], []
    for case in cases:
        name = case.attrib["name"]
        key = (case.attrib["classname"], name)
        require(name and key not in seen, "pytest 检查项重复或为空")
        seen.add(key)
        if case.find("error") is not None or case.find("failure") is not None:
            failed.append(name)
        if case.find("skipped") is not None:
            # 只接受上游明确的平台分支及禁止外网时不适用的 GitHub 测试。
            permitted = (name == "test_discover真实网络"
                         or (sys.platform != "linux" and name.startswith("test_linux"))
                         or (sys.platform != "darwin" and name.startswith(("test_T14_", "test_T9_macOS"))))
            require(suite == "functional" and permitted, "必测 pytest 用例跳过")
            skipped.append(name)
    require(not set(failed).intersection(skipped), "pytest 结果冲突")
    return entry(suite, "divergence" if failed else "pass", total=expected,
                 passed=expected - len(skipped) - len(failed), skipped=skipped, failed=failed)


def pytest_suite(mat, work, output, suite):
    # 允许已安装的 pytest 依赖，禁用用户自启动插件，隔离 HOME 后不依赖用户配置。
    spec = importlib.util.find_spec("pytest")
    require(spec and spec.origin, "缺少 pytest")
    work.mkdir(parents=True, exist_ok=True)
    output.mkdir(parents=True, exist_ok=True)
    env = isolated(work)
    env.update(PYTHONPATH=str(Path(spec.origin).parents[1]), ZHUYE_BIN=str(mat.binary))
    junit = f"{suite}-junit.xml"
    if suite == "functional":
        # 保留上游断言，仅将导出副本中的共享目录探针移到可写但不在沙箱允许列表的兄弟目录。
        path = mat.src / "tests/functional/tools/test_tools.py"
        source = path.read_text(encoding="utf-8")
        outside = work / "probe"
        outside.mkdir()
        shared = 'Path("/Users/Shared") if sys.platform == "darwin" else Path("/dev/shm")'
        require(source.count(shared) == 2, "上游沙箱探针路径已变化")
        path.write_text(source.replace(shared, f"Path({str(outside)!r})"), encoding="utf-8")
    else:
        # 上游测试需要两个开关同时开启，网关模式跳过模型清单和凭据探测。
        env.update(ZHUYE_LIVE="1", ZHUYE_LIVE_GATEWAY="1")
    if suite == "functional" and os.name != "nt":
        env.update(ZHUYE_TEST_ARTIFACTS=str(work), PYTEST_ADDOPTS="-p no:cacheprovider")
        command = ["bash", "tests/functional/run.sh"]
    else:
        command = [sys.executable, "-B", "-m", "pytest", "-p", "no:cacheprovider", "--tb=short",
                   "-q", f"tests/{suite}", f"--junitxml={work / junit}"]
    result = run(command, cwd=mat.src, env=env, timeout=2400)
    require((work / junit).is_file(), f"{suite} 未生成 JUnit，退出码 {result.returncode}")
    # JUnit 保留名称、计数和结论，不对外发布 traceback、命令、原始请求或会话内容。
    doc = ET.parse(work / junit)
    for node in doc.iter():
        if node.tag in ("system-out", "system-err", "failure", "error", "skipped"):
            node.clear()
    doc.write(output / junit, encoding="utf-8", xml_declaration=True)
    verdict = read_junit(output / junit, suite)
    require(result.returncode == EXIT[verdict["verdict"]], "pytest 退出码与 JUnit 不符")
    return verdict


def cli_names(mat, env):
    result = run([sys.executable, "-B", "-c", "from cli_e2e_scenarios import SCENARIOS;print(*sorted(SCENARIOS))"],
                 cwd=mat.src / "tests/live", env=env)
    names = result.stdout.decode().split()
    require(result.returncode == 0 and len(set(names)) == len(names) == 85 and all(
        re.fullmatch("[a-zA-Z0-9_-]+", n) for n in names), "上游 CLI 网关需要 85 个独立场景")
    return names


def cli_result(raw, name, code):
    checks = raw.get("checks")
    require(raw.get("scenario") == name and isinstance(checks, list) and checks, "CLI 场景身份不符或无检查项")
    for item in checks:
        require(isinstance(item.get("name"), str) and item["name"].strip()
                and item.get("status") in ("pass", "fail"), "网关检查项为空或跳过")
    failed = any(c["status"] == "fail" for c in checks)
    require(raw.get("status") == ("FAIL" if failed else "PASS") and code == int(failed), "网关退出码与业务检查不符")
    return entry(name, "divergence" if failed else "pass", checks=len(checks),
                 failed=[c["name"] for c in checks if c["status"] == "fail"])


def check_eval(data, names, binary_sha, cases_sha):
    require(data["gateway_self_check"] is True and data["offline_self_check"] is True and
            data["repetitions"] == 1 and data["case_sha256"] == cases_sha, "未执行指定的离线网关自检")
    require(len(set(names)) == len(names) == 18 and set(data["versions"]) == {"baseline", "candidate"},
            "评测自检需要完整的双侧 18 例")
    failed = []
    for role, info in data["versions"].items():
        results = info["results"]
        require(info["sha256"] == binary_sha and Counter(r["name"] for r in results) == Counter(names),
                "评测二进制或场景不匹配")
        for row in results:
            require(row["status"] in ("pass", "fail"), "评测缺少可用观察结果")
            if row["status"] != "pass":
                failed.append(f"{role}/{row['name']}")
    return entry("eval", "divergence" if failed else "pass", total=36, passed=36-len(failed), failed=failed)


def gateway(mat, work, output):
    env = isolated(work)
    names = cli_names(mat, env)
    env.update(ZHUYE_E2E_GATEWAY="1", ZHUYE_BIN=str(mat.binary), ZHUYE_E2E_BIN=str(mat.binary))
    live = mat.src / "tests/live"
    results = []
    # cli_e2e.sh 固定写 /tmp。直接调用原逐场景执行器，避免中间 shell 丢失退出码和路径隔离。
    for name in names:
        print(f"CLI 网关 {name}", flush=True)
        with tempfile.TemporaryDirectory(dir=work) as stage:
            raw = Path(stage) / "result.json"
            cmd = [sys.executable, "-B", str(live / "cli_e2e_run.py"), "--gateway", "--scenario", name,
                   "--work", str(Path(stage) / "workspace"), "--toml", str(live / "cli_e2e.example.toml"),
                   "--bin", str(mat.binary), "--result", str(raw)]
            try:
                result = run(cmd, cwd=mat.src, env=env, timeout=150)
                detail = load(raw)
                row = cli_result(detail, name, result.returncode)
                dest = output / "cli" / name
                dest.mkdir(parents=True)
                write_json(dest / "result.json", {"scenario": name, "status": detail["status"],
                           "checks": [{"name": c["name"], "status": c["status"], "detail": ""}
                                      for c in detail["checks"]]})
            except (InfraError, subprocess.TimeoutExpired, ValueError, KeyError) as exc:
                row = entry(name, "infra_error", detail=type(exc).__name__)
            results.append(row)
    try:
        results.append(pytest_suite(mat, work / "protocol", output, "live"))
    except InfraError as exc:
        results.append(entry("live", "infra_error", detail=str(exc)[:120]))
    except AssertionError as exc:
        results.append(entry("live", "divergence", detail=str(exc)[:120]))
    try:
        scorer = build.executable(mat.src / "target", "zhuye-eval-score")
        cases = mat.src / "tests/eval/cases.json"
        case_names = [case["name"] for case in load(cases)]
        cmd = [sys.executable, "-B", "tests/eval/run.py", "--baseline", str(mat.binary), "--candidate", str(mat.binary),
               "--model", "gateway", "--base-url", "http://127.0.0.1:0", "--scorer", str(scorer),
               "--output", str(work / "eval"), "--repetitions", "1", "--gateway", "--mode", "observe"]
        result = run(cmd, cwd=mat.src, env=env, timeout=1200)
        report = load(work / "eval/report.json")
        row = check_eval(report, case_names, mat.info["sha256"], digest(cases))
        require(result.returncode == 0, "上游评测执行失败")
        for block in report["versions"].values():
            block["results"] = [{k: r[k] for k in ("name", "status")} for r in block["results"]]
            block.pop("path", None)
        (output / "eval").mkdir(parents=True, exist_ok=True)
        write_json(output / "eval/report.json", report)
        results.append(row)
    except (InfraError, subprocess.TimeoutExpired, OSError) as exc:
        results.append(entry("eval", "infra_error", detail=type(exc).__name__))
    except (AssertionError, KeyError, ValueError) as exc:
        results.append(entry("eval", "divergence", detail=str(exc)[:120]))
    return results


def paired_tools(events):
    """先在原始提交内验证一一配对，再移除易变的提交和调用 ID。"""
    current, seen, tools = {}, set(), []
    for event in events:
        msg = event["msg"]
        kind = msg["type"]
        if kind not in ("tool_call_begin", "tool_call_end"):
            continue
        key = event["id"], msg["call_id"]
        check(all(key), "工具缺少归属")
        if kind == "tool_call_begin":
            check(key not in seen and msg["tool_name"], "重复工具调用")
            seen.add(key)
            current[key] = len(tools)
            tools.append({"name": msg["tool_name"]})
        else:
            check(key in current and type(msg.get("is_error")) is bool, "回执缺失、重复或归属错误")
            tools[current.pop(key)]["is_error"] = msg["is_error"]
    check(not current, "调用缺少回执")
    return tools


def diff_oracle(name, data, events):
    expected = {
        "bash_readonly_gate": (3, [("bash", False), ("bash", True), ("bash", False)], [], {}),
        "bash_redirect": (2, [("bash", True)] * 2, ["bash"], {}),
        "write_default_mode": (1, [("write", False)], [], {"out.txt": "seed-default"}),
        "crash_resume": (2, [], [], {}),
        "tool_error_recovery": (1, [("read", True), ("write", False)], [],
                                {"part1.json": '{"value": 7}', "result.json": '{"label": "差分", "sum": 7}'}),
    }
    turns, tools, approvals, files = expected[name]
    check(data["turns"] == [{"terminal": "turn_complete", "status": "success"}] * turns and not data["errors"],
          "终态或错误不符合事故预期")
    check(data["tools"] == paired_tools(events) == [{"name": n, "is_error": failed} for n, failed in tools],
          "工具顺序、次数或执行结果不符")
    check(data["approvals"] == approvals and data["files"] == files, "审批或文件副作用不符")
    starts = [e for e in events if e["msg"]["type"] == "turn_started"]
    ends = [e for e in events if e["msg"]["type"] == "turn_complete"]
    check(len(starts) == len(ends) == turns and len({e["id"] for e in starts}) == turns,
          "回合数量或归属错误")
    for start, end in zip(starts, ends):
        check(start["id"] == end["id"] and start["msg"]["turn_id"] == end["msg"]["turn_id"], "终态回合不匹配")
    if name == "bash_redirect":
        request = next(e for e in events if e["msg"]["type"] == "approval_request")
        check(request["id"] == starts[1]["id"] and request["msg"]["request_id"], "重定向审批未绑定到默认档")
    if name == "crash_resume":
        check(data["rollout_types"].count("input_disposition") >= 2 and "稳定检查点" in data["text"],
              "强杀恢复缺少持久化检查点")
    else:
        check(data["text"] == "完成" * turns, "回复文本不符合预期")


def event_counts(events):
    return Counter(e["msg"]["type"] for e in events if e["msg"]["type"] != "submission_closed")


def check_changes(base, candidate, approved):
    for kind, count in base.items():
        check(candidate[kind] == count, "基线已有事件被删除或重复")
    for kind in candidate.keys() - base.keys():
        check("event:" + kind in approved, "未批准的新增事件")


def has_history(request, markers):
    messages = request.get("messages", [])
    index = 0
    for message in messages:
        if index == len(markers):
            return False
        role, marker = markers[index]
        if message.get("role") == role and marker in json.dumps(message.get("content"), ensure_ascii=False):
            index += 1
            if index == len(markers):
                return True
    return False


def cross_resume(work, baseline, candidate):
    """用旧版写入、终止进程，再观察新版首个请求中真正送给模型的历史。"""
    wire, gateway_mod, _ = upstream_modules(candidate)
    ScriptedGateway = gateway_mod.ScriptedGateway
    work.mkdir(parents=True, exist_ok=True)
    clean_env = isolated(work)
    home, ws = work / "home", work / "ws"
    (home / ".zhuye").mkdir(parents=True)
    ws.mkdir()
    box = wire.Sandbox(home, ws)
    user, answer, followup = "remember OLD-741", "stored CHECK-653", "recall the code"
    gateway = ScriptedGateway(script=[{"type": "text", "text": answer}, {"type": "text", "text": "NEW-442"}])
    try:
        with mock.patch.dict(os.environ, clean_env, clear=True):
            return _cross_resume_body(work, wire, gateway, baseline, candidate, home, ws,
                                     box, user, answer, followup)
    finally:
        gateway.close()


def _cross_resume_body(work, wire, gateway, baseline, candidate, home, ws,
                       box, user, answer, followup):
        (home / ".zhuye/config.toml").write_text(
            '[hooks]\nenabled=[]\n[[model_group]]\nid="stub"\nendpoint="openai"\napi_key=""\n'
            f'base_url="{gateway.base_url}"\n[active]\ngroup="stub"\n', encoding="utf-8")
        sid = None
        for i, (binary, prompt, reply) in enumerate(((baseline.binary, user, answer), (candidate.binary, followup, "NEW-442"))):
            wire.ZHUYE_BIN = binary
            with wire.ServeSession(box, args=["--resume", sid] if i else [],
                                   env={"ZHUYE_MODEL": "stub/stub-1", "ZHUYE_MODELS_DEV_REFRESH": "0"}) as session:
                configured = session.wait_global(lambda e: e["msg"]["type"] == "session_configured")
                if i:
                    check(configured["msg"]["session_id"] == sid, "新版未绑定历史会话")
                events = session.submit({"type": "user_input", "items": [{"type": "text", "text": prompt}]})
                check([e["msg"].get("status") for e in events if e["msg"]["type"] == "turn_complete"] == ["success"],
                      "跨版本续聊未正常收尾")
                check("".join(e["msg"]["delta"] for e in events if e["msg"]["type"] == "agent_message_delta") == reply,
                      "跨版本回复不符")
                records = wire.wait_rollout_record_type(home, "input_disposition", min_count=i + 1)
                check(len(wire.rollout_files(home)) == 1 and reply in json.dumps(records, ensure_ascii=False),
                      "跨版本历史被分叉或未持久化")
                if not i:
                    sid = wire.rollout_thread_id(home)
                    session.kill()
                    session._proc.wait(timeout=5)
        check(len(gateway.requests) == 2 and has_history(gateway.requests[-1], [
            ("user", user), ("assistant", answer), ("user", followup)]), "候选请求缺失旧版历史")
        return entry("cross_version_resume", turns=2, history=True)


def upgrade(mat, base, work, output):
    _, _, diff = upstream_modules(mat)

    cases = diff.load_cases()
    require(len(cases) == 5 and {c["id"] for c in cases} == DIFF_IDS and all(c["kind"] == c["id"] for c in cases),
            "上游差分清单必须包含五个指定用例")
    raw = work / "diff"
    cmd = [sys.executable, "-B", "tests/verification/differential.py", "--baseline", str(base.binary),
           "--candidate", str(mat.binary), "--output", str(raw)]
    process = run(cmd, cwd=mat.src, env=isolated(work), timeout=900)
    report = load(raw / "report.json")
    require(report["baseline"]["sha256"] == base.info["sha256"] and report["candidate"]["sha256"] == mat.info["sha256"]
            and process.returncode == EXIT[report["verdict"]]
            and Counter(row["id"] for row in report["results"]) == Counter(DIFF_IDS), "差分身份、退出码或字段不符")
    results = []
    for case in cases:
        name = case["id"]
        raw_row = next(r for r in report["results"] if r["id"] == name)
        status = raw_row["verdict"]
        check(status in EXIT, "上游差分结论无效")
        row = entry(name, status, kind=name, divergences=[])
        if status != "infra_error":
            try:
                projections, counts = [], []
                for role in ("baseline", "candidate"):
                    root = raw / role / name
                    events, projection = load(root / "events.json"), load(root / "projection.json")
                    check(diff.project(events, projection["files"], projection.get("rollout_types")) == projection,
                          "原始事件和上游投影不一致")
                    diff_oracle(name, projection, events)
                    check(not diff.check_case_oracle(case, projection), "上游事故预期不符")
                    projections.append(projection)
                    counts.append(event_counts(events))
                approved = case.get("approved_differences", [])
                check_changes(*counts, approved)
                check(not diff.compare(*projections, approved) and status == "pass" and not raw_row["divergences"],
                      "上游差分存在分歧")
                row.update(events=dict(counts[1]), tools=projections[1]["tools"], approvals=projections[1]["approvals"],
                           files=sorted(projections[1]["files"]))
            except AssertionError as exc:
                row.update(verdict="divergence", divergences=[str(exc)])
        results.append(row)
    require(report["verdict"] == aggregate(report["results"]), "差分汇总与逐项结果不符")
    try:
        results.append(cross_resume(work / "resume", base, mat))
    except InfraError as exc:
        results.append(entry("cross_version_resume", "infra_error", detail=str(exc)[:120]))
    except AssertionError:
        results.append(entry("cross_version_resume", "divergence", divergences=["跨版本续聊预期不符"]))
    return results


def submodule_snapshot():
    """记录父仓与上游子模块身份，验证前后必须一致。"""
    base = {**os.environ, "GIT_OPTIONAL_LOCKS": "0", "GIT_NO_LAZY_FETCH": "1"}

    def call(*args):
        result = build.run(["git", "--no-replace-objects", "--no-optional-locks", *args],
                           cwd=ROOT, env=base, timeout=30)
        require(result.returncode == 0, "缺少本地 Git 提交或对象")
        return result.stdout.decode().strip()

    return {"parent": call("rev-parse", "HEAD"),
            "gitlink": call("rev-parse", "HEAD:zhuye-agent"),
            "submodule": call("-C", "zhuye-agent", "rev-parse", "HEAD"),
            "dirty": call("-C", "zhuye-agent", "status", "--porcelain")}


def target_output(args, kind):
    path = Path(args.output) if args.output else build.TARGET / "agent-verification" / "results" / kind
    resolved = path.resolve()
    allowed = (build.TARGET.resolve(), (ROOT / ".test-results").resolve())
    require(any(resolved == root or root in resolved.parents for root in allowed),
            "输出目录必须位于父仓 target/ 或 .test-results/")
    return resolved


def verify_unchanged(before):
    require(submodule_snapshot() == before, "上游子模块或父仓状态在验证期间发生变化")


def result_summary(kind, rows, ref, mat, output, **extra):
    verdict = aggregate(rows)
    summary = {"suite": kind, "verdict": verdict, "parent_sha": ref[0], "agent_sha": ref[1],
               "binary_sha256": mat.info["sha256"], "output": str(output), "results": rows, **extra}
    write_json(output / "summary.json", summary)
    print(json.dumps({"suite": kind, "verdict": verdict, "output": str(output),
                      "results": [{"id": row["id"], "verdict": row["verdict"]} for row in rows]},
                     ensure_ascii=False))
    return EXIT[verdict]


def run_suite(kind, args):
    before = submodule_snapshot()
    output = target_output(args, kind)
    output.mkdir(parents=True, exist_ok=True)
    with build.workspace() as work:
        env = isolated(work)
        ref = build.revision(args.ref, env)
        mat = build.prepare(work, ref, args.no_build)
        if kind == "functional":
            rows = [pytest_suite(mat, work / "functional", output, "functional")]
        else:
            rows = gateway(mat, work, output)
        verify_unchanged(before)
        return result_summary(kind, rows, ref, mat, output)


def run_upgrade(args):
    before = submodule_snapshot()
    base_ref = (args.base if args.base is not None else os.environ.get("AGENT_BASE_SHA", "")).strip()
    require(base_ref, "缺少升级基线（--base 或 AGENT_BASE_SHA）")
    output = target_output(args, "upgrade")
    output.mkdir(parents=True, exist_ok=True)
    with build.workspace() as work:
        env = isolated(work)
        base = build.revision(base_ref, env)
        candidate = build.revision(args.ref, env)
        require(base[1] != candidate[1], "基线与候选引擎提交相同，阻断误用同一物料")
        base_mat = build.prepare(work / "base", base, args.no_build)
        cand_mat = build.prepare(work / "cand", candidate, args.no_build)
        require(base_mat.info["sha256"] != cand_mat.info["sha256"],
                "基线与候选二进制摘要相同，阻断误用同一物料")
        rows = upgrade(cand_mat, base_mat, work / "upgrade", output)
        verify_unchanged(before)
        return result_summary("upgrade", rows, candidate, cand_mat, output,
                              base_parent_sha=base[0], base_agent_sha=base[1],
                              base_binary_sha256=base_mat.info["sha256"])


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="suite", required=True)
    for name in ("functional", "gateway"):
        item = sub.add_parser(name, help=f"运行锁定版上游 {name}")
        item.add_argument("--ref", default="HEAD")
        item.add_argument("--no-build", action="store_true")
        item.add_argument("--output", default=None)
    item = sub.add_parser("upgrade", help="运行 gitlink 升级差分")
    item.add_argument("--base", default=None)
    item.add_argument("--ref", default="HEAD")
    item.add_argument("--no-build", action="store_true")
    item.add_argument("--output", default=None)
    args = parser.parse_args(argv)
    try:
        if args.suite in ("functional", "gateway"):
            return run_suite(args.suite, args)
        return run_upgrade(args)
    except InfraError as exc:
        print(f"未验证或基础设施错误：{exc}", file=sys.stderr)
        return EXIT["infra_error"]
    except AssertionError as exc:
        print(f"验证失败：{exc}", file=sys.stderr)
        return EXIT["divergence"]


if __name__ == "__main__":
    sys.exit(main())
