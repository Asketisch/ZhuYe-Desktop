#!/usr/bin/env python3
"""桌面端性能门禁脚本自测：校验 Cargo profile 推导与超时诊断返回。"""

from __future__ import annotations

import importlib
import subprocess
import sys
import unittest
from pathlib import Path
from unittest import mock


TESTS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(TESTS_DIR))
perf = importlib.import_module("performance")


class PerformanceScriptTest(unittest.TestCase):
    """performance.py 必须正确复用打包 profile 并保留超时诊断输出。"""

    def test_resolve_profile_prefers_explicit_env(self) -> None:
        with mock.patch.dict(perf.os.environ, {"ZHUYE_PERF_CARGO_PROFILE": "release-fast"}, clear=False):
            self.assertEqual(perf._resolve_cargo_profile(Path("target/debug/zhuye-desktop")), "release-fast")

    def test_resolve_profile_infers_release_directories(self) -> None:
        with mock.patch.dict(perf.os.environ, {"ZHUYE_PERF_CARGO_PROFILE": ""}, clear=False):
            self.assertEqual(perf._resolve_cargo_profile(Path("target/release-fast/zhuye-desktop")), "release-fast")
            self.assertEqual(perf._resolve_cargo_profile(Path("target/release/zhuye-desktop.exe")), "release")
            self.assertIsNone(perf._resolve_cargo_profile(Path("target/debug/zhuye-desktop")))

    def test_cargo_profile_args_mapping(self) -> None:
        self.assertEqual(perf._cargo_profile_args(None), [])
        self.assertEqual(perf._cargo_profile_args("debug"), [])
        self.assertEqual(perf._cargo_profile_args("test"), [])
        self.assertEqual(perf._cargo_profile_args("release"), ["--release"])
        self.assertEqual(perf._cargo_profile_args("release-fast"), ["--profile", "release-fast"])

    def test_cargo_target_args_mapping(self) -> None:
        self.assertEqual(perf._cargo_target_args(None), [])
        self.assertEqual(perf._cargo_target_args("aarch64-pc-windows-msvc"), ["--target", "aarch64-pc-windows-msvc"])
        with mock.patch.dict(perf.os.environ, {"ZHUYE_PERF_CARGO_TARGET": "aarch64-pc-windows-msvc"}, clear=False):
            self.assertEqual(perf._resolve_cargo_target(), "aarch64-pc-windows-msvc")
        with mock.patch.dict(perf.os.environ, {"ZHUYE_PERF_CARGO_TARGET": "  "}, clear=False):
            self.assertIsNone(perf._resolve_cargo_target())

    def test_run_returns_diagnostic_result_on_timeout(self) -> None:
        timeout_exc = subprocess.TimeoutExpired(
            cmd=["cargo", "test"],
            timeout=1500,
            output=b"Compiling gpui\n",
            stderr=b"progress line\n",
        )
        with mock.patch.object(perf.subprocess, "run", side_effect=timeout_exc):
            res = perf.run(["cargo", "test"])
        self.assertEqual(res.returncode, 124)
        self.assertIn("Compiling gpui", res.stdout)
        self.assertIn("progress line", res.stderr)
        self.assertIn("命令超时", res.stderr)

    def test_parse_args_cold_start_only_flag_and_env(self) -> None:
        with mock.patch.dict(perf.os.environ, {"ZHUYE_PERF_MODE": ""}, clear=False):
            self.assertFalse(perf._parse_args([]).cold_start_only)
            self.assertTrue(perf._parse_args(["--cold-start-only"]).cold_start_only)
        with mock.patch.dict(perf.os.environ, {"ZHUYE_PERF_MODE": "cold-start"}, clear=False):
            self.assertTrue(perf._parse_args([]).cold_start_only)


if __name__ == "__main__":
    unittest.main()
