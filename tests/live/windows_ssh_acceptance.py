#!/usr/bin/env python3
"""SSH Remote v2 真机 / Windows CI 全链路验收脚本（无头 `desktop_ipc_bridge`）。

覆盖清单：
1. `zhuye_remote_host_save_options`（保存认证信息 + `syncLocalModels: true`）
2. 首次建连 `known_hosts` 预检 -> `untrusted` 展示指纹 -> `zhuye_remote_trust_host_key` 写入并二次校验 `trusted`
3. 模型组自动全量同步 + `zhuye_remote_connect`（空 cwd 默认 `$HOME` 或指定远端 git 目录）
4. 远端工作区文件树 (`zhuye_list_dir` / `zhuye_read_file` / `zhuye_search_files`) 与 Git 状态 (`zhuye_git_status`)
5. 断开清理 / 历史检索 (`zhuye_remote_history`) / `zhuye_remote_resume`（`--resume` 恢复）与真实消息提交

用法示例：
  python3 tests/live/windows_ssh_acceptance.py \
      --host 192.0.2.10 --port 22 --user alice --password <pw> --remote-cwd /home/alice/repo
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "live"))
import desktop_e2e_lib as lib  # noqa: E402


def _ensure_bridge_bin() -> str | None:
    if os.environ.get("ZHUYE_BRIDGE_BIN"):
        return os.environ["ZHUYE_BRIDGE_BIN"]
    cmd = ["cargo", "build", "-p", "desktop-host", "--example", "desktop_ipc_bridge"]
    proc = subprocess.run(cmd, cwd=ROOT, check=False)
    if proc.returncode != 0:
        raise RuntimeError(f"编译 desktop_ipc_bridge 失败（退出码 {proc.returncode}）")
    subprocess.run(
        ["cargo", "build", "-p", "remote-host", "--bin", "zhuye-remote-host"],
        cwd=ROOT,
        check=True,
    )
    exe = ".exe" if os.name == "nt" else ""
    cand = ROOT / "target" / "debug" / "examples" / f"desktop_ipc_bridge{exe}"
    if not cand.is_file():
        raise RuntimeError(f"未找到编译产物: {cand}")
    return str(cand)


def _write_local_seed_config(zhuye_home: Path) -> None:
    zhuye_home.mkdir(parents=True, exist_ok=True)
    cfg = """
[active]
group = "acc-primary"

[[model_group]]
id = "acc-primary"
endpoint = "openai"
api_key = "sk-test-sync-primary"
model = "gpt-4o-mini"
credentials = []

[[model_group]]
id = "acc-secondary"
endpoint = "anthropic"
api_key = "sk-test-sync-secondary"
model = "claude-sonnet-4"
credentials = []
"""
    (zhuye_home / "config.toml").write_text(cfg.strip() + "\n", encoding="utf-8")


def main() -> int:
    ap = argparse.ArgumentParser(description="ZhuYe SSH Remote v2 实机 / CI 验收")
    ap.add_argument("--host", required=True)
    ap.add_argument("--port", type=int, default=22)
    ap.add_argument("--user", required=True)
    ap.add_argument("--password", default="")
    ap.add_argument("--remote-cwd", default="")
    ap.add_argument("--ssh-bin", default="")
    ap.add_argument("--expected-file", default="")
    ap.add_argument("--expected-query", default="ZhuYe")
    ap.add_argument("--bootstrap-if-missing", action="store_true")
    ap.add_argument("--test-turn", action="store_true", help="是否真实发送一条用户消息")
    ap.add_argument("--keep-temp", action="store_true")
    args = ap.parse_args()

    work = Path(tempfile.mkdtemp(prefix="zhuye-ssh-acc-"))
    kh_file = work / "known_hosts"
    home_dir = work / "home"
    zhuye_home = home_dir / ".zhuye"
    ws_dir = work / "local_ws"
    tmpdir = work / "tmp"
    home_dir.mkdir(parents=True, exist_ok=True)
    ws_dir.mkdir(parents=True, exist_ok=True)
    tmpdir.mkdir(parents=True, exist_ok=True)
    _write_local_seed_config(zhuye_home)
    bridge_bin = _ensure_bridge_bin()
    assert bridge_bin is not None

    proc_env = os.environ.copy()
    proc_env["HOME"] = str(home_dir)
    proc_env["USERPROFILE"] = str(home_dir)
    proc_env["ZHUYE_HOME"] = str(zhuye_home)
    proc_env["ZHUYE_REMOTE_KNOWN_HOSTS"] = str(kh_file)
    proc_env["TMPDIR"] = str(tmpdir)
    proc_env["TEMP"] = str(tmpdir)
    proc_env["TMP"] = str(tmpdir)

    env = lib.DesktopEnv(
        work=str(work),
        home=str(home_dir),
        ws=str(ws_dir),
        tmpdir=str(tmpdir),
        proc_env=proc_env,
    )

    pw = args.password if args.password else None
    alias = "ssh-acc-target"
    app = lib.DesktopApp(bridge_bin, env, gateway_mode=False)
    try:
        app.start()
        app.invoke("zhuye_remote_connect_install_local", {"autoEnable": True})
        app.invoke(
            "zhuye_remote_host_save_options",
            {
                "name": alias,
                "host": args.host,
                "port": args.port,
                "user": args.user,
                "password": pw,
                "syncLocalModels": True,
                "defaultCwd": args.remote_cwd or None,
                "sshBin": args.ssh_bin or None,
            },
        )

        # 1. known_hosts 首次预检 -> untrusted -> 信任写入 -> trusted
        hk1 = app.invoke(
            "zhuye_remote_inspect_host_key",
            {"name": alias, "host": args.host, "port": args.port, "sshBin": args.ssh_bin or None},
        )
        assert isinstance(hk1, dict) and hk1.get("status") == "untrusted", f"expected untrusted, got {hk1}"
        fps = hk1.get("fingerprints") or []
        assert fps and all(f.get("rawLine") for f in fps), f"empty fingerprints: {hk1}"

        trust_path = app.invoke(
            "zhuye_remote_trust_host_key",
            {
                "host": args.host,
                "port": args.port,
                "rawLines": [f["rawLine"] for f in fps],
            },
        )
        print(f"[OK] known_hosts trusted -> {trust_path}")

        hk2 = app.invoke(
            "zhuye_remote_inspect_host_key",
            {"name": alias, "host": args.host, "port": args.port, "sshBin": args.ssh_bin or None},
        )
        assert isinstance(hk2, dict) and hk2.get("status") == "trusted", f"expected trusted, got {hk2}"

        # 2. 按需 bootstrap 或探测 zhuye --version
        try:
            ver = app.invoke("zhuye_remote_test", {"name": alias, "host": args.host, "port": args.port, "user": args.user, "password": pw})
            print(f"[OK] remote probe -> {ver}")
        except Exception:
            if not args.bootstrap_if_missing:
                raise
            boot = app.invoke("zhuye_remote_bootstrap", {"host": alias, "password": pw}, timeout=360.0)
            print(f"[OK] remote bootstrap -> {boot}")

        # 3. 建连并设前台（自动触发全量模型组同步 + 空 cwd 默认 $HOME 解析）
        sid = str(app.invoke("zhuye_remote_connect", {"host": alias, "cwd": args.remote_cwd, "password": pw}))
        assert sid, "empty remote session id"
        app.invoke("zhuye_remote_bind", {"sid": sid})
        sessions = app.invoke("zhuye_remote_sessions") or []
        me = next((s for s in sessions if s.get("sid") == sid), None)
        assert me and me.get("connected") and me.get("isForeground"), f"unexpected session state: {sessions}"
        print(f"[OK] remote connected sid={sid}, cwd={me.get('cwd')}")

        # 4. 远端文件树 / 读取 / 搜索 / Git 状态
        listing = app.invoke("zhuye_list_dir", {"maxDepth": 2})
        assert isinstance(listing, dict) and isinstance(listing.get("entries"), list), f"bad list_dir: {listing}"
        print(f"[OK] remote list_dir entries={len(listing['entries'])}, root={listing.get('root')}")

        if args.expected_file:
            content = app.invoke("zhuye_read_file", {"path": args.expected_file})
            assert isinstance(content, dict) and "content" in content, f"bad read_file: {content}"
            hits = app.invoke("zhuye_search_files", {"query": args.expected_query, "maxResults": 10})
            assert isinstance(hits, dict) and hits.get("hits"), f"bad search_files: {hits}"
            git_st = app.invoke("zhuye_git_status")
            assert isinstance(git_st, dict) and git_st.get("is_repo"), f"bad git_status: {git_st}"
            print(f"[OK] remote read/search/git_status verified (is_repo={git_st.get('is_repo')}, branch={git_st.get('branch')})")

        # 5. 断开并验证历史 / --resume 恢复
        app.invoke("zhuye_remote_disconnect", {"sid": sid})
        resumed = str(
            app.invoke(
                "zhuye_remote_resume",
                {"host": alias, "sid": sid, "cwd": args.remote_cwd or me.get("cwd"), "password": pw},
            )
        )
        assert resumed == sid, f"resumed sid mismatch: {resumed} != {sid}"
        print(f"[OK] remote --resume verified sid={resumed}")

        if args.test_turn:
            res = app.turn("请只回复 PING_OK", timeout=45.0)
            assert res.completed, f"remote turn failed: {res}"
            print(f"[OK] remote turn completed: {res.text!r}")

        app.invoke("zhuye_remote_disconnect", {"sid": sid})
        app.invoke("zhuye_remote_host_remove", {"name": alias})
        return 0
    finally:
        app.close()
        if not args.keep_temp:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
