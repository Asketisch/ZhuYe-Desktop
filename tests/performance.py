#!/usr/bin/env python3
"""桌面端性能门禁:冷启动、GPUI 帧预算与宿主机大数据预算。"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

# Windows 控制台默认 cp1252/cp936 编码，直接 print 中文会抛 UnicodeEncodeError；
# 统一把 stdout/stderr 重配为 UTF-8，保证 runners（en-US 为 cp1252）上可正常输出。
try:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
except (AttributeError, ValueError):
    pass

ROOT = Path(__file__).resolve().parents[1]
_DEFAULT_BIN = ROOT / ("target/release/zhuye-desktop.exe" if os.name == "nt" else "target/release/zhuye-desktop")
_OVERRIDE_BIN = os.environ.get("ZHUYE_PERF_BIN")
if _OVERRIDE_BIN:
    _override_path = Path(_OVERRIDE_BIN)
    BINARY = _override_path if _override_path.is_absolute() else (ROOT / _override_path)
else:
    BINARY = _DEFAULT_BIN


_CARGO_TIMEOUT = int(os.environ.get("ZHUYE_PERF_TIMEOUT") or "1500")


def _resolve_cargo_profile(binary: Path = BINARY) -> str | None:
    profile = os.environ.get("ZHUYE_PERF_CARGO_PROFILE", "").strip()
    if profile:
        return profile
    if binary.parent.name in ("release-fast", "release"):
        return binary.parent.name
    return None


def _cargo_profile_args(profile: str | None) -> list[str]:
    if not profile or profile in ("debug", "test"):
        return []
    if profile == "release":
        return ["--release"]
    return ["--profile", profile]


def _resolve_cargo_target() -> str | None:
    target = os.environ.get("ZHUYE_PERF_CARGO_TARGET", "").strip()
    return target or None


def _cargo_target_args(target: str | None) -> list[str]:
    if not target:
        return []
    return ["--target", target]


def _decode_timeout_stream(stream: str | bytes | None) -> str:
    if stream is None:
        return ""
    if isinstance(stream, bytes):
        return stream.decode("utf-8", "replace")
    return stream


def run(command: list[str], *, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    try:
        return subprocess.run(
            command,
            cwd=ROOT,
            env=env,
            capture_output=True,
            text=True,
            timeout=_CARGO_TIMEOUT,
        )
    except subprocess.TimeoutExpired as exc:
        stdout = _decode_timeout_stream(exc.stdout)
        stderr = _decode_timeout_stream(exc.stderr)
        timeout_msg = f"\n[ERROR] 命令超时（{_CARGO_TIMEOUT}s）: {' '.join(command)}\n"
        return subprocess.CompletedProcess(
            args=command,
            returncode=124,
            stdout=stdout,
            stderr=f"{stderr}{timeout_msg}",
        )


def _parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="桌面端性能门禁:冷启动、GPUI 帧预算与宿主机大数据预算")
    parser.add_argument(
        "--cold-start-only",
        action="store_true",
        default=(os.environ.get("ZHUYE_PERF_MODE", "").strip().lower() == "cold-start"),
        help="仅运行打包后二进制冷启动验证（跳过 release-fast 下二次重编译 cargo test 基准）",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = _parse_args(argv)
    if not BINARY.is_file():
        print(f"[ERROR] 缺少二进制:{BINARY};可先执行 bash scripts/build.sh --fast 并设 ZHUYE_PERF_BIN", file=sys.stderr)
        return 2

    launch_cmd = [str(BINARY)]
    if sys.platform.startswith("linux") and not os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
        xvfb = shutil.which("xvfb-run")
        if xvfb:
            launch_cmd = [xvfb, "-a", str(BINARY)]

    report: dict[str, object] = {}
    cold_start_seconds: list[float] = []
    with tempfile.TemporaryDirectory(prefix="zhuye-desktop-perf-") as home_name:
        env = os.environ.copy()
        env["HOME"] = home_name
        env["USERPROFILE"] = home_name
        env["ZHUYE_HEADLESS"] = "1"
        for _ in range(3):
            started = time.monotonic()
            process = subprocess.Popen(
                launch_cmd,
                cwd=ROOT,
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=(os.name != "nt"),
            )
            time.sleep(3)
            elapsed = time.monotonic() - started
            if process.poll() is not None:
                print(f"[ERROR] 冷启动 3s 内退出:{process.returncode}", file=sys.stderr)
                return 1
            if os.name != "nt":
                try:
                    os.killpg(os.getpgid(process.pid), signal.SIGTERM)
                except OSError:
                    process.terminate()
            else:
                process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                if os.name != "nt":
                    try:
                        os.killpg(os.getpgid(process.pid), signal.SIGKILL)
                    except OSError:
                        process.kill()
                else:
                    process.kill()
                process.wait(timeout=5)
            if elapsed > 10:
                print(f"[ERROR] 冷启动超过 10s:{elapsed:.3f}s", file=sys.stderr)
                return 1
            cold_start_seconds.append(round(elapsed, 3))
        report["cold_start_seconds"] = cold_start_seconds

    if not args.cold_start_only:
        profile_args = _cargo_profile_args(_resolve_cargo_profile())
        target_args = _cargo_target_args(_resolve_cargo_target())

        frontend = run(["cargo", "test", "--locked", *profile_args, *target_args, "-p", "gpui", "--lib", "--features", "test-support", "perf_tests", "--", "--nocapture"])
        report["frontend_perf"] = {
            "returncode": frontend.returncode,
            "stdout_tail": frontend.stdout[-2000:],
        }
        if frontend.returncode != 0:
            print(frontend.stdout + frontend.stderr, file=sys.stderr)
            return 1

        backend = run(["cargo", "test", "--locked", *profile_args, *target_args, "-p", "desktop-host", "--test", "perf_budgets", "--", "--nocapture"])
        report["backend_perf"] = {
            "returncode": backend.returncode,
            "stdout_tail": backend.stdout[-2000:],
        }
        if backend.returncode != 0:
            print(backend.stdout + backend.stderr, file=sys.stderr)
            return 1
    else:
        report["mode"] = "cold-start-only"

    result_dir = ROOT / ".test-results"
    result_dir.mkdir(exist_ok=True)
    (result_dir / "desktop-performance.json").write_text(
        json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print("PASS", json.dumps(report, ensure_ascii=False, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
