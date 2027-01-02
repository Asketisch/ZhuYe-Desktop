#!/usr/bin/env python3
"""锁定版上游适配器与差分判定的反例自测（离线，不触发构建）。"""
from __future__ import annotations

import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest import mock
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import agent_build as build
import agent_stress
import agent_upstream as up


def temp_dir():
    (ROOT / "target").mkdir(exist_ok=True)
    return tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="ut-upstream-")


def write_junit(path: Path, suite: str, count: int, *, failures=(), skipped=()) -> None:
    root = ET.Element("testsuite", name=suite)
    for index in range(count):
        name = f"test_{suite}_{index}"
        if suite == "functional" and index == 0:
            name = "test_discover真实网络" if skipped else name
        case = ET.SubElement(root, "testcase", classname=f"suite.{suite}", name=name)
        if name in skipped:
            ET.SubElement(case, "skipped")
        if name in failures:
            ET.SubElement(case, "failure", message="boom")
    ET.ElementTree(root).write(path, encoding="utf-8", xml_declaration=True)


class AggregateAndDeltaTest(unittest.TestCase):
    def test_aggregate_divergence_over_infra_over_pass(self):
        self.assertEqual(up.aggregate([{"verdict": "pass"}]), "pass")
        self.assertEqual(up.aggregate([{"verdict": "pass"}, {"verdict": "infra_error"}]), "infra_error")
        self.assertEqual(up.aggregate([{"verdict": "infra_error"}, {"verdict": "divergence"}]), "divergence")

    def test_check_changes_blocks_deleted_or_duplicated_event(self):
        up.check_changes({"a": 2}, {"a": 2}, [])
        with self.assertRaisesRegex(AssertionError, "删除或重复"):
            up.check_changes({"a": 2}, {"a": 1}, [])
        with self.assertRaisesRegex(AssertionError, "删除或重复"):
            up.check_changes({"a": 1}, {"a": 2}, ["event:a"])

    def test_check_changes_requires_approval_for_new_event(self):
        with self.assertRaisesRegex(AssertionError, "未批准"):
            up.check_changes({"a": 1}, {"a": 1, "b": 1}, [])
        up.check_changes({"a": 1}, {"a": 1, "b": 1}, ["event:b"])

    def test_event_counts_ignores_serve_only_close(self):
        events = [
            {"msg": {"type": "turn_started"}},
            {"msg": {"type": "submission_closed"}},
            {"msg": {"type": "turn_complete"}},
        ]
        self.assertEqual(dict(up.event_counts(events)), {"turn_started": 1, "turn_complete": 1})

    def test_cross_resume_body_binds_every_name(self):
        """跨版本续做体内不得引用未绑定的名字（曾因漏传参导致 NameError）。"""
        import ast
        import builtins
        import inspect
        import textwrap

        tree = ast.parse(textwrap.dedent(inspect.getsource(up._cross_resume_body)))
        function = tree.body[0]
        bound = {arg.arg for arg in function.args.args + function.args.kwonlyargs}
        for node in ast.walk(function):
            if isinstance(node, ast.Name) and isinstance(node.ctx, (ast.Store, ast.Del)):
                bound.add(node.id)
            elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                bound.add(node.name)
            elif isinstance(node, ast.ExceptHandler) and node.name:
                bound.add(node.name)
            elif isinstance(node, (ast.Import, ast.ImportFrom)):
                for alias in node.names:
                    bound.add((alias.asname or alias.name).split(".")[0])
        used = {node.id for node in ast.walk(function)
                if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load)}
        missing = sorted(used - bound - set(dir(up)) - set(dir(builtins)))
        self.assertEqual(missing, [], f"跨版本续做体引用未绑定名字: {missing}")

    def test_has_history_requires_order_not_just_presence(self):
        request = {"messages": [
            {"role": "user", "content": "remember OLD-741"},
            {"role": "assistant", "content": "stored CHECK-653"},
            {"role": "user", "content": "recall the code"},
        ]}
        self.assertTrue(up.has_history(request, [
            ("user", "OLD-741"), ("assistant", "CHECK-653"), ("user", "recall the code")]))
        self.assertFalse(up.has_history(request, [
            ("user", "recall the code"), ("user", "OLD-741")]))
        self.assertFalse(up.has_history({"messages": []}, [("user", "OLD-741")]))


class CliResultTest(unittest.TestCase):
    def raw(self, status: str, checks: list[dict], name: str = "alpha"):
        return {"scenario": name, "status": status, "checks": checks}

    def test_pass_and_fail_mapping(self):
        row = up.cli_result(self.raw("PASS", [{"name": "一", "status": "pass"}]), "alpha", 0)
        self.assertEqual(row["verdict"], "pass")
        row = up.cli_result(self.raw("FAIL", [{"name": "一", "status": "fail"}]), "alpha", 1)
        self.assertEqual(row["verdict"], "divergence")
        self.assertEqual(row["failed"], ["一"])

    def test_exit_code_or_skip_mismatch_blocks(self):
        with self.assertRaises(up.InfraError):
            up.cli_result(self.raw("PASS", [{"name": "一", "status": "pass"}]), "alpha", 1)
        with self.assertRaises(up.InfraError):
            up.cli_result(self.raw("PASS", [{"name": "一", "status": "skip"}]), "alpha", 0)
        with self.assertRaises(up.InfraError):
            up.cli_result(self.raw("PASS", []), "alpha", 0)
        with self.assertRaises(up.InfraError):
            up.cli_result(self.raw("PASS", [{"name": "一", "status": "pass"}]), "beta", 0)


class JUnitGateTest(unittest.TestCase):
    def test_functional_requires_full_count_and_rejects_unexpected_skip(self):
        with temp_dir() as tmp:
            root = Path(tmp)
            ok = root / "functional.xml"
            write_junit(ok, "functional", 583, skipped=("test_discover真实网络",))
            row = up.read_junit(ok, "functional")
            self.assertEqual(row["verdict"], "pass")
            self.assertEqual(row["skipped"], ["test_discover真实网络"])
            short = root / "short.xml"
            write_junit(short, "functional", 582)
            with self.assertRaises(up.InfraError):
                up.read_junit(short, "functional")
            extra_skip = root / "skip.xml"
            write_junit(extra_skip, "functional", 583, skipped=("test_functional_3",))
            with self.assertRaisesRegex(up.InfraError, "跳过"):
                up.read_junit(extra_skip, "functional")

    def test_failure_marks_divergence_and_live_count(self):
        with temp_dir() as tmp:
            root = Path(tmp)
            bad = root / "bad.xml"
            write_junit(bad, "functional", 583, failures=("test_functional_9",))
            row = up.read_junit(bad, "functional")
            self.assertEqual(row["verdict"], "divergence")
            self.assertEqual(row["failed"], ["test_functional_9"])
            live = root / "live.xml"
            write_junit(live, "live", 16)
            self.assertEqual(up.read_junit(live, "live")["total"], 16)

    def test_pytest_suite_requires_pytest(self):
        with temp_dir() as tmp:
            with mock.patch.object(up.importlib.util, "find_spec", return_value=None):
                with self.assertRaisesRegex(up.InfraError, "pytest"):
                    up.pytest_suite(mock.Mock(src=Path(tmp)), Path(tmp) / "w", Path(tmp) / "o", "live")


class BaselineGateTest(unittest.TestCase):
    def test_missing_baseline_blocks_without_build(self):
        with temp_dir() as tmp, mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("AGENT_BASE_SHA", None)
            err = io.StringIO()
            with redirect_stderr(err):
                code = up.main(["upgrade", "--no-build", "--output", str(Path(tmp) / "out")])
            self.assertEqual(code, 2)
            self.assertIn("缺少升级基线", err.getvalue())

    def test_unresolvable_baseline_blocks(self):
        with temp_dir() as tmp:
            err = io.StringIO()
            with redirect_stderr(err):
                code = up.main(["upgrade", "--base", "0123456", "--no-build",
                                "--output", str(Path(tmp) / "out")])
            self.assertEqual(code, 2)
            self.assertIn("基础设施错误", err.getvalue())

    def test_executable_hashes_rejects_missing_material(self):
        with temp_dir() as tmp:
            with self.assertRaises(up.InfraError):
                build.executable_hashes(Path(tmp))


class StressPendingTest(unittest.TestCase):
    def test_stress_reports_pending_and_nonzero(self):
        out = io.StringIO()
        with redirect_stdout(out):
            code = agent_stress.main([])
        self.assertEqual(code, 2)
        report = json.loads(out.getvalue())
        self.assertEqual(report["verdict"], "pending")


if __name__ == "__main__":
    unittest.main()
