"""ZhuYe-Desktop 两段式发版门禁与 pre-push tag 守卫单元测试。"""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS_DIR = ROOT / "scripts"
sys.path.insert(0, str(SCRIPTS_DIR))

import check_release_ready  # noqa: E402


class DesktopReleaseGateTest(unittest.TestCase):
    """覆盖 tag 解析、远端 ci/docs-gate/release 判定、CHANGELOG 与 pre-push 门禁。"""

    def test_tag解析与远端运行状态判定(self) -> None:
        target = check_release_ready.parse_tag_target("v0.1.1")
        self.assertEqual(target.version, "0.1.1")
        # Desktop 默认不强制重复跑 6 平台 release.yml（ci 已含 package-and-perf）
        self.assertEqual(
            [w.workflow_name for w in target.workflows],
            ["ci", "docs-gate"],
        )
        drill_target = check_release_ready.parse_tag_target("v0.1.1", require_release_drill=True)
        self.assertEqual(
            [w.workflow_name for w in drill_target.workflows],
            ["ci", "docs-gate", "release"],
        )

        for bad in ("v1", "0.1.1", "plugin-kms-v0.1.0"):
            with self.assertRaises(ValueError):
                check_release_ready.parse_tag_target(bad)

        runs_ok = [
            {
                "databaseId": 1,
                "workflowName": "ci",
                "status": "completed",
                "conclusion": "cancelled",
                "event": "push",
                "headBranch": "main",
                "createdAt": "2026-12-14T10:00:00Z",
                "url": "https://example.com/1",
            },
            {
                "databaseId": 2,
                "workflowName": "ci",
                "status": "completed",
                "conclusion": "success",
                "event": "push",
                "headBranch": "main",
                "createdAt": "2026-12-14T10:05:00Z",
                "url": "https://example.com/2",
            },
            {
                "databaseId": 3,
                "workflowName": "docs-gate",
                "status": "completed",
                "conclusion": "success",
                "event": "push",
                "headBranch": "main",
                "createdAt": "2026-12-14T10:06:00Z",
                "url": "https://example.com/3",
            },
            {
                "databaseId": 4,
                "workflowName": "release",
                "status": "completed",
                "conclusion": "success",
                "event": "workflow_dispatch",
                "headBranch": "main",
                "createdAt": "2026-12-14T10:10:00Z",
                "url": "https://example.com/4",
            },
        ]
        ok, statuses = check_release_ready.evaluate_workflow_runs(runs_ok, drill_target.workflows)
        self.assertTrue(ok)
        self.assertTrue(all(s.state == "pass" for s in statuses))

        ok_miss, miss_statuses = check_release_ready.evaluate_workflow_runs(
            runs_ok[:3], drill_target.workflows
        )
        self.assertFalse(ok_miss)
        self.assertEqual(
            next(s for s in miss_statuses if s.spec.workflow_name == "release").state,
            "missing",
        )

        # 未触发 release 演练时，仅凭 ci + docs-gate 即满足默认门禁
        ok_default, _ = check_release_ready.evaluate_workflow_runs(
            runs_ok[:3], target.workflows
        )
        self.assertTrue(ok_default)

        ok_fail, fail_statuses = check_release_ready.evaluate_workflow_runs(
            [
                *runs_ok,
                {
                    "databaseId": 5,
                    "workflowName": "docs-gate",
                    "status": "completed",
                    "conclusion": "failure",
                    "event": "push",
                    "headBranch": "main",
                    "createdAt": "2026-12-14T10:20:00Z",
                    "url": "https://example.com/5",
                },
            ],
            target.workflows,
        )
        self.assertFalse(ok_fail)
        self.assertEqual(
            next(s for s in fail_statuses if s.spec.workflow_name == "docs-gate").state,
            "fail",
        )

    def test_打包链敏感路径检测与gitlink解析(self) -> None:
        self.assertTrue(check_release_ready.is_release_pipeline_file(".github/workflows/release.yml"))
        self.assertTrue(check_release_ready.is_release_pipeline_file("scripts/stage-cef-bundle.sh"))
        self.assertTrue(check_release_ready.is_release_pipeline_file(".github/actions/setup-linux-gpui/action.yml"))
        self.assertFalse(check_release_ready.is_release_pipeline_file("crates/gpui/src/main.rs"))
        self.assertFalse(check_release_ready.is_release_pipeline_file("docs/architecture/architecture.md"))

        pinned = check_release_ready.resolve_pinned_submodule_sha(ROOT, "HEAD")
        self.assertRegex(pinned, r"^[0-9a-f]{40}$")
        repo_slug, branch = check_release_ready.read_submodule_config(ROOT)
        self.assertEqual(repo_slug, "Asketisch/ZhuYe")
        self.assertEqual(branch, "main")

    def test_当前仓库版本继承与CHANGELOG拦截(self) -> None:
        cur = check_release_ready.read_workspace_version(ROOT)
        self.assertTrue(cur)
        errs_real, pinned_real = check_release_ready.validate_local_state(
            ROOT,
            check_release_ready.parse_tag_target(f"v{cur}"),
            check_submodule_remote=False,
        )
        self.assertEqual(errs_real, [])
        self.assertIsNotNone(pinned_real)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp)
            shutil.copy2(ROOT / "Cargo.toml", tmp_root / "Cargo.toml")
            for rel in check_release_ready.WORKSPACE_MEMBER_MANIFESTS:
                dst = tmp_root / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(ROOT / rel, dst)
            (tmp_root / "docs/development").mkdir(parents=True, exist_ok=True)
            (tmp_root / "docs/development/changelog.md").write_text(
                "## 未发布\n\n(无)\n", encoding="utf-8"
            )
            sub = tmp_root / "zhuye-agent"
            sub.mkdir()
            subprocess.run(["git", "-C", str(sub), "init", "-q"], check=True)
            errs, _ = check_release_ready.validate_local_state(
                tmp_root,
                check_release_ready.parse_tag_target(f"v{cur}"),
                check_submodule_remote=False,
            )
            self.assertTrue(any("changelog.md" in e for e in errs))

    def test_pre_push钩子仅拦截发布tag且普通分支零阻塞放行(self) -> None:
        head_sha = subprocess.check_output(
            ["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True
        ).strip()
        gate = str(SCRIPTS_DIR / "git_pre_push_tag_gate.sh")

        branch_push = subprocess.run(
            ["bash", gate, "origin", "https://example.com/repo.git"],
            input=f"refs/heads/main {head_sha} refs/heads/main {head_sha}\n",
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(branch_push.returncode, 0, branch_push.stderr)

        delete_tag = subprocess.run(
            ["bash", gate, "origin", "https://example.com/repo.git"],
            input=f"(delete) {'0'*40} refs/tags/v0.1.0 {head_sha}\n",
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(delete_tag.returncode, 0, delete_tag.stderr)

        bad_tag = subprocess.run(
            ["bash", gate, "origin", "https://example.com/repo.git"],
            input=f"refs/tags/v99.99.99 {head_sha} refs/tags/v99.99.99 {'0'*40}\n",
            env={
                **os.environ,
                "ZHUYE_SKIP_REMOTE_TAG_GATE": "1",
                "ZHUYE_IN_RELEASE_GATE_TEST": "1",
            },
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertNotEqual(bad_tag.returncode, 0)

    def test_release演练覆盖latest_json且create_tag拒绝无模式直推(self) -> None:
        rel_yml = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        release_block = rel_yml.split("  release:", 1)[1]
        self.assertNotIn(
            "runs-on: ubuntu-latest\n    if: github.event_name == 'push'",
            release_block,
        )
        self.assertIn("if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')", release_block)
        self.assertIn("gen-latest-json.sh", release_block)
        self.assertIn("gen-desktop-release-notes.py", release_block)

        bare = subprocess.run(
            ["bash", str(SCRIPTS_DIR / "create_tag.sh")],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertNotEqual(bare.returncode, 0)
        self.assertIn("--prepare", bare.stderr)
        self.assertIn("--tag", bare.stderr)

        help_res = subprocess.run(
            ["bash", str(SCRIPTS_DIR / "create_tag.sh"), "--help"],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(help_res.returncode, 0, help_res.stderr)
        self.assertIn("--status", help_res.stdout)

    def test_prepare锁文件刷新守卫不误中止(self) -> None:
        """锁文件被刷新后阶段一必须继续:守卫不能写成函数末尾的 `&&` 链。

        历史坑:`git diff --quiet -- Cargo.lock && die ...` 若是函数最后一条命令,
        锁文件一旦真的有 diff(刷新成功),`git diff --quiet` 返回 1,函数即以 1 退出,
        `set -e` 下阶段一没有任何提示直接中止。
        """
        script = (SCRIPTS_DIR / "create_tag.sh").read_text(encoding="utf-8")
        start = script.index("bump_promote_and_refresh_lock()")
        end = script.index("\n}\n", start) + len("\n}\n")
        func = script[start:end]

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            (repo / "Cargo.toml").write_text(
                '[workspace.package]\nversion = "0.1.8"\n', encoding="utf-8"
            )
            (repo / "CHANGELOG.md").write_text(
                "## 未发布\n\n- 条目\n\n## 0.1.7 — 2026-12-30\n\n- 旧版本\n",
                encoding="utf-8",
            )
            (repo / "Cargo.lock").write_text("# 旧锁文件\n", encoding="utf-8")
            for argv in (
                ["git", "init", "-q"],
                ["git", "add", "."],
                ["git", "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"],
            ):
                subprocess.run(argv, cwd=repo, check=True, capture_output=True, text=True)
            # 模拟 cargo check 刷新后的锁文件:与 HEAD 存在 diff
            (repo / "Cargo.lock").write_text("# 已刷新锁文件\n", encoding="utf-8")

            harness = "\n".join(
                [
                    "set -euo pipefail",
                    'die() { echo "FAIL: $*" >&2; exit 1; }',
                    f"ROOT={repo}",
                    f"CARGO_TOML={repo}/Cargo.toml",
                    f"CHANGELOG={repo}/CHANGELOG.md",
                    # cargo 桩:跳过真实编译,版本刷新由内嵌 python 完成
                    "cargo() { :; }",
                    "cargo_version() { sed -n 's/^version = \"\\(.*\\)\"/\\1/p' \"$CARGO_TOML\" | head -n1; }",
                    func,
                    "bump_promote_and_refresh_lock 0.1.8 0.1.9",
                    'echo "FUNC_OK"',
                ]
            )
            proc = subprocess.run(["bash", "-c", harness], capture_output=True, text=True, check=False)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertIn("FUNC_OK", proc.stdout)

if __name__ == "__main__":
    unittest.main()
