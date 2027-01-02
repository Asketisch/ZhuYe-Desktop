#!/usr/bin/env python3
"""覆盖清单校验器的反例自测：漂移必须被阻断，正常清单必须通过。"""
from __future__ import annotations

import copy
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_agent_coverage as cov  # noqa: E402


class ManifestDrift(unittest.TestCase):
    """对真实清单逐项注入漂移，每种都必须报错。"""

    @classmethod
    def setUpClass(cls):
        cls.data = cov.load_manifest()
        cls.discovered = cov.discover(cls.data)

    def rejects(self, mutate, needle: str):
        data = copy.deepcopy(self.data)
        mutate(data)
        with self.assertRaises(ValueError, msg=needle) as caught:
            cov.validate_manifest(data, discovered=self.discovered)
        self.assertIn(needle, str(caught.exception))

    def test_正常清单通过(self):
        validated = cov.validate_manifest(self.data, discovered=self.discovered)
        report = cov.build_report(self.data, validated)
        # 登记数 = 基线基线集合 + 经审查的新增登记（基线只是子集）。
        self.assertEqual(report["registered"]["desktop"],
                         len(self.data["baseline"]["desktop"])
                         + len(self.data["new_since_baseline"]["desktop"]))
        # 并行清单负责的委派场景单列，不混入本清单登记数。
        self.assertEqual(report["registered"]["desktop"] + report["delegated"]["desktop"],
                         len(validated["cases"]["desktop"]))
        self.assertEqual(report["execution"]["executed"], 0)

    def test_旅程缺失字段(self):
        self.rejects(lambda d: d["journeys"]["J01"].pop("start"), "缺少 start")

    def test_未知清点来源(self):
        def mutate(d):
            d["journeys"]["J01"]["inventory"]["Widget"] = ["x"]
        self.rejects(mutate, "未知清点来源")

    def test_清点项不存在(self):
        def mutate(d):
            d["journeys"]["J01"]["inventory"]["Op"].append("nonexistent_op")
        self.rejects(mutate, "不存在 nonexistent_op")

    def test_清点项未分类(self):
        def mutate(d):
            for journey in d["journeys"].values():
                if "user_input" in journey["inventory"].get("Op", []):
                    journey["inventory"]["Op"].remove("user_input")
        self.rejects(mutate, "未分类 ['user_input']")

    def test_层任务未注册(self):
        self.rejects(lambda d: d["tasks"].__setitem__("desktop", "agent.nope"), "层任务未注册")

    def test_旅程任务未注册(self):
        def mutate(d):
            d["journeys"]["J01"]["task_ids"].append("agent.nope")
        self.rejects(mutate, "任务未注册")

    def test_用例不存在(self):
        def mutate(d):
            d["journeys"]["J01"]["branches"]["settings"]["layers"]["desktop"]["no_such_scenario"] = ["x"]
        self.rejects(mutate, "用例不存在 no_such_scenario")

    def test_断言被删除(self):
        def mutate(d):
            d["journeys"]["J01"]["branches"]["settings"]["layers"]["desktop"]["config_reload_and_models"].append("不存在的断言")
        self.rejects(mutate, "断言不存在")

    def test_必需断言为空(self):
        def mutate(d):
            d["journeys"]["J01"]["branches"]["settings"]["layers"]["desktop"]["config_reload_and_models"] = []
        self.rejects(mutate, "缺少必需断言")

    def test_用例重复归属(self):
        def mutate(d):
            d["journeys"]["J01"]["branches"]["trace"]["layers"]["desktop"]["activity_traces_spans_stats"] = \
                d["journeys"]["J01"]["branches"]["settings"]["layers"]["desktop"]["config_reload_and_models"]
        self.rejects(mutate, "断言不存在")

    def test_基线场景未映射(self):
        def mutate(d):
            # 把某个基线场景从旅程映射中拿走：仅留在基线清单不算已映射。
            for journey in d["journeys"].values():
                for branch in journey["branches"].values():
                    desktop = branch["layers"].get("desktop")
                    if isinstance(desktop, dict) and "cross_process_restart" in desktop:
                        desktop.pop("cross_process_restart")
        self.rejects(mutate, "基线场景未映射")

    def test_基线场景被删除必须阻断(self):
        # 从基线移除一个仍存在且已映射的场景：新增登记里没有它，阻断。
        self.rejects(lambda d: d["baseline"]["desktop"].remove("cross_process_restart"),
                     "新增场景未登记迁移 ['cross_process_restart']")

    def test_新增场景必须登记迁移(self):
        def mutate(d):
            d["new_since_baseline"]["desktop"].append("ghost_new")
        self.rejects(mutate, "登记但不存在 ['ghost_new']")

    def test_基线场景不存在(self):
        self.rejects(lambda d: d["baseline"]["desktop"].append("ghost_scenario"), "基线场景不存在")

    def test_rust测试不存在(self):
        def mutate(d):
            path = next(iter(d["rust_files"]))
            d["rust_files"][path]["J01"].append("no_such_test")
        self.rejects(mutate, "Rust 测试不存在")

    def test_functional测试不存在(self):
        def mutate(d):
            path = next(iter(d["functional_files"]))
            d["functional_files"][path][list(d["functional_files"][path])[0]].append("no_such_test")
        self.rejects(mutate, "functional 测试不存在")

    def test_缺口缺少到期日(self):
        def mutate(d):
            d["journeys"]["J11"]["branches"]["lagged"]["layers"]["desktop"].pop("expires")
        self.rejects(mutate, "缺口字段无效")

    def test_缺口已过期(self):
        data = copy.deepcopy(self.data)
        data["journeys"]["J11"]["branches"]["lagged"]["layers"]["desktop"]["expires"] = "2000-01-01"
        with self.assertRaisesRegex(ValueError, "缺口过期"):
            cov.validate_manifest(data, discovered=self.discovered, today=cov.date(2027, 1, 2))

    def test_委派分组不存在(self):
        def mutate(d):
            d["delegated"]["desktop"]["no_such_group"] = "tests/regressions.json"
        self.rejects(mutate, "委派分组不存在 no_such_group")

    def test_委派场景仍被旅程映射(self):
        def mutate(d):
            d["journeys"]["J01"]["branches"]["settings"]["layers"]["desktop"]["inflight_hot_switch"] = ["任意断言"]
        self.rejects(mutate, "委派场景仍被旅程映射 inflight_hot_switch")

    def test_委派场景必须在并行清单登记(self):
        data = copy.deepcopy(self.data)
        with mock.patch.object(cov, "referenced_cases", return_value=set()):
            with self.assertRaisesRegex(ValueError, "未在 tests/regressions.json 登记"):
                cov.validate_manifest(data, discovered=self.discovered)


class ReceiptGating(unittest.TestCase):
    """已登记不等于已验证：回执必须同版本、同批次、必要断言齐全。"""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)

    def write(self, name, **overrides):
        base = {"scenario": name, "run_id": "run-1", "revision": "r1", "gitlink": "g1", "status": "PASS",
                "checks": [{"id": "x", "name": "x", "kind": "business", "status": "pass"}]}
        base.update(overrides)
        path = self.dir / f"{name}.json"
        path.write_text(json.dumps(base, ensure_ascii=False), encoding="utf-8")
        return path

    def load(self, required):
        return cov.load_receipts(cov.load_manifest(), self.dir, required, "r1", "g1")

    def test_空目录被拒绝(self):
        with self.assertRaisesRegex(ValueError, "回执目录为空"):
            self.load({})

    def test_回执与版本不符(self):
        self.write("a", revision="r0")
        with self.assertRaisesRegex(ValueError, "版本不一致"):
            self.load({"a": []})

    def test_回执与引擎版本不符(self):
        self.write("a", gitlink="g0")
        with self.assertRaisesRegex(ValueError, "gitlink 不一致"):
            self.load({"a": []})

    def test_混合批次被拒绝(self):
        self.write("a")
        self.write("b", run_id="run-2")
        with self.assertRaisesRegex(ValueError, "批次不一致"):
            self.load({"a": [], "b": []})

    def test_未登记场景回执被拒绝(self):
        self.write("ghost")
        with self.assertRaisesRegex(ValueError, "未登记场景回执"):
            self.load({"a": []})

    def test_缺少必要断言即使全部通过也不能算验证(self):
        self.write("a")
        with self.assertRaisesRegex(ValueError, "缺少必要断言"):
            self.load({"a": ["必须存在的业务断言"]})

    def test_零业务断言回执被拒绝(self):
        self.write("a", checks=[{"id": "f", "name": "f", "kind": "fixture", "status": "pass"}], status="FAIL")
        with self.assertRaisesRegex(ValueError, "没有业务断言"):
            self.load({"a": []})

    def test_正常回执通过(self):
        self.write("a", checks=[{"id": "x", "name": "x", "kind": "business", "status": "pass"}])
        rows, run_id = self.load({"a": ["x"]})
        self.assertEqual(run_id, "run-1")
        self.assertEqual(rows["a"]["status"], "PASS")

    def test_委派场景回执不归本清单(self):
        self.write("inflight_hot_switch", revision="other")
        self.write("a")
        rows, _ = self.load({"a": []})
        self.assertEqual(set(rows), {"a"})

    def test_只有委派场景回执被拒绝(self):
        self.write("inflight_hot_switch")
        with self.assertRaisesRegex(ValueError, "回执缺少本清单场景"):
            self.load({"a": []})


class CliReportsExecution(unittest.TestCase):

    def test_仅登记与回执模式(self):
        env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}
        out = subprocess.run([sys.executable, "-B", str(cov.__file__)], capture_output=True, text=True, env=env)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertIn("仅核对登记", out.stdout)
        with tempfile.TemporaryDirectory() as tmp:
            out = subprocess.run([sys.executable, "-B", str(cov.__file__), "--receipts", tmp, "--require-verified"],
                                 capture_output=True, text=True, env=env)
        self.assertEqual(out.returncode, 1)
        self.assertIn("回执目录为空", out.stderr)


if __name__ == "__main__":
    unittest.main()
