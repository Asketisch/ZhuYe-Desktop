#!/usr/bin/env python3
"""diff 触发可靠性选择器的自测：验证规则结构完整性与路径匹配保序语义。"""

from __future__ import annotations

import importlib
import sys
import unittest
from pathlib import Path


TESTS_DIR = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TESTS_DIR))
sys.path.insert(0, str(Path(__file__).resolve().parent))

registry = importlib.import_module("test_registry")
selector = importlib.import_module("select_reliability")


class ReliabilitySelectorTest(unittest.TestCase):
    """规则表引用与路径匹配必须准确且可维护。"""

    def test_rules_reference_valid_tasks(self) -> None:
        rules = selector.load_rules()
        self.assertTrue(rules, "reliability.json 不应为空")
        for rule in rules:
            for tid in rule["task_ids"]:
                self.assertIn(tid, registry.TASKS, f"规则 {rule['id']} 引用了未知任务 {tid}")

    def test_gpui_and_host_paths_trigger_expected_tasks(self) -> None:
        rules = selector.load_rules()
        picked = selector.selected_tasks(
            rules,
            [
                "crates/zhuye-desktop-host/src/services/config.rs",
                "crates/zhuye-gpui/src/stores/reducer.rs",
                "crates/zhuye-gpui/src/ui/harness/sidebar.rs",
            ],
        )
        self.assertEqual(
            picked,
            [
                "desktop.contract.ipc",
                "desktop.static",
                "desktop.contract.replay",
                "desktop.component.frontend",
                "desktop.e2e.native",
            ],
        )

    def test_unrelated_paths_select_nothing(self) -> None:
        rules = selector.load_rules()
        self.assertEqual(selector.selected_tasks(rules, ["README.md", "docs/user-guide.md"]), [])


if __name__ == "__main__":
    unittest.main()
