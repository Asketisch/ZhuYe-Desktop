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
                "crates/desktop-host/src/services/config.rs",
                "crates/gpui/src/stores/reducer.rs",
                "crates/gpui/src/ui/harness/sidebar/mod.rs",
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
        self.assertEqual(selector.selected_tasks(rules, ["README.md", "docs/guides/user-guide.md"]), [])

    def test_state_domain_bridge_and_live_paths_trigger_expected_tasks(self) -> None:
        """12 月 31 日修复改到的宿主状态路径当时没有任何规则命中，现须被选中。"""
        rules = selector.load_rules()
        picked = selector.selected_tasks(
            rules,
            [
                "crates/desktop-host/src/state/reload.rs",
                "crates/desktop-host/src/state.rs",
                "crates/desktop-host/src/domain/insights/traces.rs",
                "crates/desktop-host/examples/desktop_ipc_bridge/ext.rs",
                "tests/live/desktop_e2e_scenarios/sc_regressions.py",
            ],
        )
        self.assertEqual(
            picked,
            [
                "desktop.unit.backend",
                "desktop.e2e.gateway",
                "desktop.component.frontend",
                "desktop.static",
            ],
        )

    def test_dec31_state_files_are_not_unmatched(self) -> None:
        rules = selector.load_rules()
        for path in (
            "crates/desktop-host/src/state/submit.rs",
            "crates/desktop-host/src/state/session_coordinator/background.rs",
        ):
            self.assertTrue(
                selector.selected_tasks(rules, [path]),
                f"{path} 必须命中可靠性规则",
            )


if __name__ == "__main__":
    unittest.main()
