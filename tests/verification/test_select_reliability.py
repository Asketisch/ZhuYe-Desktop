#!/usr/bin/env python3
"""diff 触发可靠性选择器的自测：验证规则结构完整性、路径匹配保序与变更口径。"""

from __future__ import annotations

import importlib
import subprocess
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
        for expected in (
            "desktop.unit.backend",
            "desktop.e2e.gateway",
            "desktop.component.frontend",
            "desktop.static",
        ):
            self.assertIn(expected, picked)
        self.assertNotIn("desktop.contract.replay", picked)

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

    def test_state_layer_and_bridge_trigger_dedicated_tasks(self) -> None:
        rules = selector.load_rules()
        picked = selector.selected_tasks(
            rules,
            ["crates/desktop-host/src/state/submit.rs", "crates/desktop-host/examples/desktop_ipc_bridge/main.rs"],
        )
        for expected in ("desktop.unit.backend", "agent.risk", "desktop.e2e.gateway"):
            self.assertIn(expected, picked)
        self.assertNotIn("desktop.contract.replay", picked)

    def test_engine_gitlink_change_selects_upgrade_suite(self) -> None:
        rules = selector.load_rules()
        picked = selector.selected_tasks(rules, ["zhuye-agent"])
        for expected in ("agent.upstream.functional", "agent.upstream.gateway", "agent.parity", "agent.upgrade"):
            self.assertIn(expected, picked)

    def test_rename_expands_to_both_paths(self) -> None:
        entries = [("R100", "crates/gpui/src/ui/new.rs", "crates/gpui/src/ui/old.rs")]
        paths = selector.expand_changed_paths(entries)
        self.assertIn("crates/gpui/src/ui/new.rs", paths)
        self.assertIn("crates/gpui/src/ui/old.rs", paths)

    def test_deleted_file_still_triggers_rule(self) -> None:
        rules = selector.load_rules()
        picked = selector.selected_tasks(rules, ["crates/desktop-host/src/services/removed.rs"])
        self.assertIn("desktop.contract.ipc", picked)

    def test_missing_baseline_blocks_selection(self) -> None:
        with self.assertRaises(SystemExit):
            selector.changed_files_from_git("0000000000000000000000000000000000000000")

    def test_expand_paths_deduplicates(self) -> None:
        entries = [
            ("M", "a.rs", ""),
            ("M", "a.rs", ""),
            ("R100", "b.rs", "a.rs"),
        ]
        paths = selector.expand_changed_paths(entries)
        self.assertEqual(paths.count("a.rs"), 1)
        self.assertEqual(sorted(paths), ["a.rs", "b.rs"])


if __name__ == "__main__":
    unittest.main()