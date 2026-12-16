"""顺序全量测试编排脚本与工作流门禁同步的 L2 守卫测试。"""

from __future__ import annotations

from pathlib import Path
import re
import stat
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCRIPTS_DIR = ROOT / "scripts"
WORKFLOWS_DIR = ROOT / ".github" / "workflows"


def _bash() -> str:
    """优先使用宿主 /bin/bash，校验 macOS Bash 3.2 兼容性。"""
    return "/bin/bash" if Path("/bin/bash").is_file() else "bash"


class VerifyScriptsTest(unittest.TestCase):
    """覆盖 verify_all.sh / docker_ci.sh / workflow.sh / release_preflight.sh 的语法与契约。"""

    def test_全部测试工作台脚本通过_bash_语法检查(self) -> None:
        bash = _bash()
        for rel in (
            "scripts/verify_all.sh",
            "scripts/docker_ci.sh",
            "scripts/workflow.sh",
            "scripts/release_preflight.sh",
        ):
            proc = subprocess.run(
                [bash, "-n", str(ROOT / rel)],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, f"{rel} 语法错误:\n{proc.stderr}")

    def test_verify_all_阶段列表与_dry_run_按序覆盖且无副作用(self) -> None:
        bash = _bash()
        verify = str(SCRIPTS_DIR / "verify_all.sh")

        lst = subprocess.run(
            [bash, verify, "--list"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(lst.returncode, 0, lst.stderr)
        expected_stages = [
            "static",
            "host-rust",
            "host-e2e",
            "macos-pkg",
            "linux-x64",
            "windows-xwin",
            "linux-arm64",
            "perf-release-dry",
            "artifacts-verify",
        ]
        last_pos = -1
        for sid in expected_stages:
            pos = lst.stdout.find(sid)
            self.assertGreater(pos, last_pos, f"--list 输出顺序异常或缺失 {sid}:\n{lst.stdout}")
            last_pos = pos

        verify_logs_root = ROOT / "target" / "verify-all"
        before_dirs = set(verify_logs_root.iterdir()) if verify_logs_root.is_dir() else set()

        dry = subprocess.run(
            [bash, verify, "--dry-run"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(dry.returncode, 0, dry.stderr)
        self.assertIn("Dry-run 预览完成", dry.stdout)
        self.assertIn("linux-x64", dry.stdout)
        self.assertIn("windows-xwin", dry.stdout)
        self.assertIn("未传 --with-linux-arm64", dry.stdout)

        after_dirs = set(verify_logs_root.iterdir()) if verify_logs_root.is_dir() else set()
        self.assertEqual(before_dirs, after_dirs, "--dry-run 不得创建日志目录")

        dry_arm = subprocess.run(
            [bash, verify, "--dry-run", "--with-linux-arm64", "--ci-only"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(dry_arm.returncode, 0, dry_arm.stderr)
        self.assertIn("--ci-only", dry_arm.stdout)
        self.assertIn("Docker Linux ARM64 全量门禁", dry_arm.stdout)

        dry_from = subprocess.run(
            [bash, verify, "--dry-run", "--from", "5"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(dry_from.returncode, 0, dry_from.stderr)
        self.assertIn("跳过 (--from=linux-x64)", dry_from.stdout)

        dry_kg = subprocess.run(
            [
                bash,
                verify,
                "--dry-run",
                "--keep-going",
                "--fast-pkg",
                "--skip-window-e2e",
                "--only",
                "static,host-e2e,windows-xwin",
            ],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(dry_kg.returncode, 0, dry_kg.stderr)
        self.assertIn("Keep-Going: true", dry_kg.stdout)
        self.assertIn("--skip-window-e2e", dry_kg.stdout)

    def test_verify_all_非法参数与阶段名_fail_closed(self) -> None:
        bash = _bash()
        verify = str(SCRIPTS_DIR / "verify_all.sh")
        bad_cases = [
            ["--unknown-flag"],
            ["--from", "not-a-stage"],
            ["--from", ""],
            ["--only", "static,bogus"],
            ["--skip", "unknown-stage"],
            ["--skip", ""],
            ["--from", "static", "--only", "host-rust"],
            ["--only", ""],
        ]
        for args in bad_cases:
            with self.subTest(args=args):
                proc = subprocess.run(
                    [bash, verify, *args],
                    cwd=str(ROOT),
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertNotEqual(proc.returncode, 0, f"应拒绝非法参数 {args}")

    def test_verify_all_不触发远端Actions或实模型_且覆盖全部本地门禁(self) -> None:
        verify_text = (SCRIPTS_DIR / "verify_all.sh").read_text(encoding="utf-8")
        docker_ci_text = (SCRIPTS_DIR / "docker_ci.sh").read_text(encoding="utf-8")
        preflight_text = (SCRIPTS_DIR / "release_preflight.sh").read_text(encoding="utf-8")

        # 严格排除触发 GitHub Actions 与真模型 API 调用
        self.assertNotIn("ci_dispatch.sh", verify_text)
        self.assertNotIn("create_tag.sh", verify_text)
        self.assertNotIn("ZHUYE_LIVE=1", verify_text)

        # Twin Guard：ci.yml runner-tests 全部 Python 测试模块必须同步到 verify_all 与 preflight
        ci_yml = (WORKFLOWS_DIR / "ci.yml").read_text(encoding="utf-8")
        runner_line = next(
            (ln for ln in ci_yml.splitlines() if "python -m unittest" in ln),
            "",
        )
        self.assertTrue(runner_line, "ci.yml 未找到 runner-tests unittest 行")
        for mod in re.findall(r"tests\.[A-Za-z0-9_.]+", runner_line):
            with self.subTest(runner_module=mod):
                self.assertIn(mod, verify_text, f"verify_all.sh 缺少 runner-tests 模块: {mod}")
                self.assertIn(mod, preflight_text, f"release_preflight.sh 缺少 runner-tests 模块: {mod}")

        # 关键本地工作流入口对齐（docs-gate / ci / release / audit）
        for token in (
            'tests/run_all.sh" static',
            'tests/run_all.sh" backend frontend',
            'tests/run_all.sh" e2e-gateway',
            'tests/run_all.sh" e2e',
            'tests/run_all.sh" artifact',
            "tests/performance.py",
            "scripts/gen-latest-json.sh",
            "scripts/gen-desktop-release-notes.py",
            "cargo-audit",
        ):
            with self.subTest(verify_token=token):
                self.assertIn(token, verify_text, f"verify_all.sh 缺少门禁覆盖: {token}")

        self.assertIn("x86_64-pc-windows-msvc", docker_ci_text)
        self.assertIn("aarch64-pc-windows-msvc", docker_ci_text)

    def test_docker_ci_防止_ensure_up_吞掉_stdin_假绿并修复_win_arm64(self) -> None:
        docker_ci = (SCRIPTS_DIR / "docker_ci.sh").read_text(encoding="utf-8")
        ensure_block = docker_ci.split("ensure_up()", 1)[1].split("\n}\n", 1)[0]
        self.assertIn("</dev/null", ensure_block)

        stdin_block = docker_ci.split("exec_in_repo_stdin()", 1)[1].split("\n}\n", 1)[0]
        self.assertIn("script_body=", stdin_block)
        self.assertLess(stdin_block.index("$(cat)"), stdin_block.index('ensure_up "$arch"'))

        self.assertIn("ZHUYE_DOCKER_RELEASE_JOBS", docker_ci)
        self.assertIn("run_linux_step", docker_ci)
        self.assertIn('exit "$LINUX_RC"', docker_ci)
        self.assertIn("run_linux_pkg()", docker_ci)
        self.assertIn("-Xclang -internal-isystem -Xclang", docker_ci)

    def test_docker_ci_无插件时自动回退到_kiri_随附_compose_与_buildx(self) -> None:
        bash = _bash()
        docker_ci = str(SCRIPTS_DIR / "docker_ci.sh")
        results_dir = ROOT / ".test-results-docker-amd64"
        existed_before = results_dir.exists()

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            app_bin = tmp_path / "Kiri.app" / "Contents" / "Resources" / "bin"
            plugins_dir = app_bin / "cli-plugins"
            path_bin = tmp_path / "path-bin"
            fake_home = tmp_path / "home"
            home_plugins = fake_home / ".docker" / "cli-plugins"
            plugins_dir.mkdir(parents=True)
            path_bin.mkdir(parents=True)
            home_plugins.mkdir(parents=True)

            # 复现宿主 ~/.docker/cli-plugins 存在失效软链的场景
            (home_plugins / "docker-compose").symlink_to("/nonexistent/orbstack/docker-compose")
            (home_plugins / "docker-buildx").symlink_to("/nonexistent/orbstack/docker-buildx")

            compose_log = tmp_path / "compose.log"
            stdin_log = tmp_path / "stdin.log"
            buildx_log = tmp_path / "buildx.log"

            docker_mock = app_bin / "docker"
            docker_mock.write_text(
                "#!/bin/sh\n"
                'for arg in "$@"; do\n'
                '  if [ "$arg" = "compose" ] || [ "$arg" = "buildx" ]; then\n'
                '    echo "unknown shorthand flag: \'p\' in -p" >&2\n'
                "    exit 125\n"
                "  fi\n"
                "done\n"
                "exit 0\n",
                encoding="utf-8",
            )
            docker_mock.chmod(docker_mock.stat().st_mode | stat.S_IXUSR)
            (path_bin / "docker").symlink_to(docker_mock)

            compose_mock = plugins_dir / "docker-compose"
            compose_mock.write_text(
                "#!/bin/sh\n"
                f'printf "%s\\n" "$*" >> "{compose_log}"\n'
                'for arg in "$@"; do\n'
                '  if [ "$arg" = "version" ]; then\n'
                '    echo "Docker Compose version v5.8.0"\n'
                "    exit 0\n"
                "  fi\n"
                '  if [ "$arg" = "exec" ]; then\n'
                f'    cat >> "{stdin_log}"\n'
                "    exit 0\n"
                "  fi\n"
                "done\n"
                "exit 0\n",
                encoding="utf-8",
            )
            compose_mock.chmod(compose_mock.stat().st_mode | stat.S_IXUSR)

            buildx_mock = plugins_dir / "docker-buildx"
            buildx_mock.write_text(
                "#!/bin/sh\n"
                f'printf "CTX=%s ARGS=%s\\n" "${{DOCKER_CONTEXT:-}}" "$*" >> "{buildx_log}"\n'
                "exit 0\n",
                encoding="utf-8",
            )
            buildx_mock.chmod(buildx_mock.stat().st_mode | stat.S_IXUSR)

            env = {
                "PATH": f"{path_bin}:/usr/bin:/bin",
                "HOME": str(fake_home),
                "ZHUYE_DOCKER_CONTEXT": "kiri",
            }
            try:
                proc_check = subprocess.run(
                    [bash, docker_ci, "check", "--arch", "amd64", "--mode", "quick", "--targets", "win-x64"],
                    cwd=str(ROOT),
                    env=env,
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(
                    proc_check.returncode,
                    0,
                    f"docker_ci check 回退失败:\nstdout:\n{proc_check.stdout}\nstderr:\n{proc_check.stderr}",
                )
                compose_calls = compose_log.read_text(encoding="utf-8")
                self.assertIn("--context kiri -p zhuye-ci-desktop-amd64", compose_calls)
                self.assertIn("up -d --no-build ci-amd64", compose_calls)
                self.assertIn("exec -T -u runner ci-amd64 env bash -ls", compose_calls)
                self.assertIn("cargo xwin check", stdin_log.read_text(encoding="utf-8"))

                proc_build = subprocess.run(
                    [bash, docker_ci, "build-image", "--arch", "amd64"],
                    cwd=str(ROOT),
                    env=env,
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(
                    proc_build.returncode,
                    0,
                    f"docker_ci build-image 回退失败:\nstdout:\n{proc_build.stdout}\nstderr:\n{proc_build.stderr}",
                )
                buildx_calls = buildx_log.read_text(encoding="utf-8")
                self.assertIn("CTX=kiri ARGS=build --load --platform linux/amd64", buildx_calls)
            finally:
                if not existed_before and results_dir.exists():
                    for p in sorted(results_dir.rglob("*"), reverse=True):
                        if p.is_dir():
                            p.rmdir()
                        else:
                            p.unlink()
                    results_dir.rmdir()

    def test_workflow_保留现有发版入口并集成_verify_all_菜单(self) -> None:
        bash = _bash()
        wf_path = SCRIPTS_DIR / "workflow.sh"
        wf_text = wf_path.read_text(encoding="utf-8")

        self.assertIn("verify_all.sh", wf_text)
        self.assertIn("ci_dispatch.sh", wf_text)
        self.assertIn("create_tag.sh", wf_text)

        quit_proc = subprocess.run(
            [bash, str(wf_path)],
            cwd=str(ROOT),
            input="q\n",
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(quit_proc.returncode, 0, quit_proc.stderr)
        self.assertIn("verify_all", quit_proc.stdout)

        bad_choice = subprocess.run(
            [bash, str(wf_path), "--once"],
            cwd=str(ROOT),
            input="99\n",
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertNotEqual(bad_choice.returncode, 0)

        all_dry = subprocess.run(
            [bash, str(wf_path), "--all", "--dry-run", "--only", "static"],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(all_dry.returncode, 0, all_dry.stderr)
        self.assertIn("static", all_dry.stdout)

        # 菜单 [8] -> 子项 5) 预览全部 9 个顺序阶段
        menu_dry = subprocess.run(
            [bash, str(wf_path), "--once"],
            cwd=str(ROOT),
            input="8\n5\n",
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(menu_dry.returncode, 0, menu_dry.stderr)
        self.assertIn("Dry-run 预览完成", menu_dry.stdout)

    def test_verify_all_失败续跑命令在_bash32_无未绑定变量(self) -> None:
        import tempfile

        bash = _bash()
        verify_src = (SCRIPTS_DIR / "verify_all.sh").read_text(encoding="utf-8")
        prefix = verify_src.split("TOTAL_START=", 1)[0].replace(
            'ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"',
            f'ROOT="{ROOT}"',
        )
        with tempfile.TemporaryDirectory() as tmp:
            helper = Path(tmp) / "verify_prefix.sh"
            helper.write_text(prefix, encoding="utf-8")
            proc = subprocess.run(
                [
                    bash,
                    "-c",
                    f'source "{helper}" --ci-only --skip host-e2e; build_resume_cmd host-rust',
                ],
                cwd=str(ROOT),
                capture_output=True,
                text=True,
                check=False,
            )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(
            proc.stdout.strip(),
            "./scripts/verify_all.sh --from host-rust --ci-only --skip host-e2e",
        )


if __name__ == "__main__":
    unittest.main()
