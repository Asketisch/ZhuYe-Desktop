"""从父仓提交的 gitlink 导出只读上游的独立副本，校验离线构建物料。"""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
from contextlib import contextmanager
from dataclasses import dataclass

ROOT = Path(__file__).resolve().parents[2]
UPSTREAM = ROOT / "zhuye-agent"
TARGET = ROOT / "target"
CACHE = TARGET / "agent-verification"
BINS = ("zhuye", "mock_plugin_hook", "mock_plugin_server", "mock_mcp_server",
        "mock_lsp_server", "zhuye-eval-score")
EXE = ".exe" if os.name == "nt" else ""
BUILD = [["build", "--offline", "--locked", "--release", "-p", "cli", "--bin", "zhuye"],
         ["build", "--offline", "--locked", "-p", "plugin", "-p", "mcp", "-p", "lsp", "-p", "eval",
          *(arg for name in BINS[1:] for arg in ("--bin", name))]]


def executable(folder: Path, name: str) -> Path:
    return folder / ("release" if name == "zhuye" else "debug") / (name + EXE)


class InfraError(Exception):
    """只使用预先约定的诊断，不回显命令行、环境、原始对话或日志。"""


def require(ok, reason: str) -> None:
    if not ok:
        raise InfraError(reason)


def digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def write_json(path: Path, data) -> None:
    path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def isolated(work: Path) -> dict[str, str]:
    # HOME 必须与临时目录平级。上游 eval 会拒绝位于 HOME 内的任务工作区。
    home, tmp = work / "home", work / "tmp"
    home.mkdir(parents=True, exist_ok=True)
    tmp.mkdir(exist_ok=True)
    env = {
        "PATH": os.pathsep.join(dict.fromkeys([str(Path(sys.executable).parent),
                                               "/usr/bin", "/bin", "/usr/sbin", "/sbin",
                                               "/usr/local/bin", "/opt/homebrew/bin"])),
        "HOME": str(home), "USERPROFILE": str(home), "TMPDIR": str(tmp),
        "TEMP": str(tmp), "TMP": str(tmp), "LANG": "en_US.UTF-8", "PYTHONUTF8": "1",
        "XDG_CONFIG_HOME": str(home / "config"), "XDG_CACHE_HOME": str(home / "cache"),
        "XDG_DATA_HOME": str(home / "data"), "PYTHONDONTWRITEBYTECODE": "1",
        "PYTHONNOUSERSITE": "1", "PYTEST_DISABLE_PLUGIN_AUTOLOAD": "1",
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "file",
        "GIT_TERMINAL_PROMPT": "0", "GIT_NO_LAZY_FETCH": "1", "GIT_OPTIONAL_LOCKS": "0",
        "GIT_CEILING_DIRECTORIES": str(TARGET), "CARGO_NET_OFFLINE": "true",
        "CARGO_HOME": str(home / "cargo"), "PIP_NO_INDEX": "1",
        "NO_PROXY": "localhost,127.0.0.1,::1", "no_proxy": "localhost,127.0.0.1,::1",
    }
    if os.name == "nt":
        for key in ("SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "SYSTEMDRIVE", "NUMBER_OF_PROCESSORS"):
            if key in os.environ:
                env[key] = os.environ[key]
        env["PATH"] = os.pathsep.join([str(Path(sys.executable).parent), os.defpath,
                                      str(Path(env.get("SYSTEMROOT", "C:/Windows")) / "System32"),
                                      *(str(Path(p).parent) for p in (shutil.which("git"), shutil.which("bash")) if p)])
    env.update(ZHUYE_MODELS_DEV_REFRESH="0", npm_config_offline="true", XDG_STATE_HOME=str(home / "state"),
               APPDATA=str(home / "AppData/Roaming"), LOCALAPPDATA=str(home / "AppData/Local"))
    # 只容许本机假 provider。禁用所有继承的代理、认证与模型配置。
    for name in ("http_proxy", "https_proxy", "all_proxy"):
        env[name] = env[name.upper()] = "http://127.0.0.1:1"
    return env


def run(cmd, *, cwd: Path, env: dict, timeout=60, stdout=subprocess.PIPE):
    with subprocess.Popen(cmd, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                          stdout=stdout, stderr=subprocess.PIPE, start_new_session=True) as p:
        try:
            out, err = p.communicate(timeout=timeout)
        except BaseException:
            try:
                if os.name == "nt":
                    p.kill()
                else:
                    os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            p.wait()
            raise
        return subprocess.CompletedProcess(cmd, p.returncode, out, err)


def git(repo: Path, args: list[str], env: dict) -> str:
    result = run(["git", "--no-replace-objects", *args], cwd=repo, env=env)
    require(result.returncode == 0, "缺少本地 Git 提交或对象")
    return result.stdout.decode().strip()


def revision(parent: str, env: dict) -> tuple[str, str]:
    require(parent == "HEAD" or re.fullmatch(r"[a-fA-F0-9]{7,40}", parent), "父提交 SHA 无效")
    parent_sha = git(ROOT, ["rev-parse", "--verify", f"{parent}^{{commit}}"], env)
    entry = git(ROOT, ["ls-tree", parent_sha, "zhuye-agent"], env)
    match = re.fullmatch(r"160000 commit ([0-9a-f]{40})\tzhuye-agent", entry)
    require(match, "父提交缺少 zhuye-agent gitlink")
    sha = match[1]
    require(git(UPSTREAM, ["cat-file", "-t", sha], env) == "commit", "上游提交缺失")
    if parent == "HEAD":
        require(git(UPSTREAM, ["rev-parse", "HEAD"], env) == sha, "上游检出与父仓 gitlink 不一致")
    return parent_sha, sha


def export(sha: str, src: Path, env: dict) -> None:
    src.mkdir()
    with tempfile.TemporaryFile(dir=src.parent) as stream:
        result = run(["git", "--no-replace-objects", "archive", "--format=tar", sha],
                     cwd=UPSTREAM, env=env, stdout=stream, timeout=120)
        require(result.returncode == 0, "上游提交导出失败")
        stream.seek(0)
        with tarfile.open(fileobj=stream, mode="r:") as archive:
            for item in archive:
                dst = src / item.name
                require(not Path(item.name).is_absolute() and ".." not in Path(item.name).parts
                        and (item.isfile() or item.isdir()), "上游导出包含非普通文件或越界路径")
                if item.isdir():
                    dst.mkdir(exist_ok=True, parents=True)
                else:
                    dst.parent.mkdir(parents=True, exist_ok=True)
                    with archive.extractfile(item) as inp, dst.open("xb") as out:
                        shutil.copyfileobj(inp, out)
                    dst.chmod(item.mode & 0o755)
    require((src / "Cargo.lock").is_file(), "上游锁文件缺失")


def build_env(env: dict, cache: Path) -> dict:
    # 仅共享 Cargo 离线索引和压缩包，不导入用户配置、令牌或挂载整个用户目录。
    cargo_home = CACHE / "cargo-home"
    registry = cargo_home / "registry"
    registry.mkdir(parents=True, exist_ok=True)
    original = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry"
    for component in ("cache", "index"):
        src = (original / component).resolve()
        require(src.is_dir(), "缺少 Cargo 离线缓存")
        dst = registry / component
        if not dst.is_symlink():
            dst.symlink_to(src, target_is_directory=True)
        require(dst.resolve() == src, "Cargo 缓存来源不一致")
    cargo = shutil.which("cargo")
    require(cargo, "缺少 Cargo")
    if rustup := shutil.which("rustup"):
        resolved = run([rustup, "which", "--toolchain", "stable", "cargo"], cwd=ROOT,
                       env={**env, "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup"))})
        require(resolved.returncode == 0, "缺少已安装的 stable 工具链")
        cargo = resolved.stdout.decode().strip()
    return {**env, "CARGO_HOME": str(cargo_home), "CARGO_TARGET_DIR": str(cache / "build"),
            "CARGO_INCREMENTAL": "0", "CARGO_CACHE_AUTO_CLEAN_FREQUENCY": "never",
            "PATH": str(Path(cargo).parent) + os.pathsep + env["PATH"]}


@dataclass(frozen=True)
class Material:
    src: Path
    info: dict

    @property
    def binary(self) -> Path:
        return executable(self.src / "target", "zhuye")


def executable_hashes(folder: Path) -> dict[str, str]:
    hashes = {}
    for name in BINS:
        path = executable(folder, name)
        require(path.is_file() and not path.is_symlink() and os.access(path, os.X_OK)
                and path.stat().st_size > 0, f"缺少可执行物料 {name}")
        hashes[name] = digest(path)
    return hashes


def stable_source(sha: str, env: dict, cache: Path) -> Path:
    """按 SHA 复用的稳定导出副本。

    构建指纹与导出路径绑定：副本路径固定后 Cargo 才能命中缓存，
    避免每次运行都从零重编同一份锁定源码。
    """
    src = cache / "src"
    marker = src / ".zhuye-export"
    if marker.is_file() and marker.read_text(encoding="utf-8").strip() == sha:
        return src
    if src.exists():
        shutil.rmtree(src)
    staging = cache / "src.staging"
    if staging.exists():
        shutil.rmtree(staging)
    export(sha, staging, env)
    (staging / ".zhuye-export").write_text(sha + "\n", encoding="utf-8")
    staging.replace(src)
    return src


def prepare(work: Path, ref: tuple[str, str], no_build: bool) -> Material:
    parent, sha = ref
    env = isolated(work)
    system, arch = platform.system(), platform.machine()
    cache = CACHE / f"{sha}-{system}-{arch}"
    cache.mkdir(parents=True, exist_ok=True)
    manifest = cache / "manifest.json"
    stable = stable_source(sha, env, cache)
    identity = {"agent_sha": sha, "os": system, "arch": arch, "features": ["default"],
                "cargo_lock_sha256": digest(stable / "Cargo.lock"), "cargo": BUILD}
    bins = cache / "build"
    cached = (manifest.is_file() and not manifest.is_symlink()
              and json.loads(manifest.read_text(encoding="utf-8")) == {**identity, "executables": executable_hashes(bins)})
    if not no_build and not cached:
        manifest.unlink(missing_ok=True)
        print(f"离线构建上游 {sha[:12]}", flush=True)
        build = build_env(env, cache)
        for args in BUILD:
            cmd = ["cargo", *args]
            if sys.platform == "darwin":
                cmd = ["/usr/bin/sandbox-exec", "-p", "(version 1)(allow default)(deny network*)", *cmd]
            result = run(cmd, cwd=stable, env=build, timeout=5400)
            if not result.returncode:
                continue
            # 仅报告 Cargo 解析出来的包名和版本，避免回显其余构建输出。
            error = re.search(rb"(?:failed to download|no matching package named) `([\w. +-]+)`", result.stderr)
            detail = f"，缺少 {error[1].decode()}" if error else ""
            raise InfraError(f"Cargo 离线锁定构建失败，退出码 {result.returncode}{detail}")
        require(digest(stable / "Cargo.lock") == identity["cargo_lock_sha256"], "构建改变了上游锁文件")
        write_json(manifest, {**identity, "executables": executable_hashes(bins)})
    require(manifest.is_file() and not manifest.is_symlink(), "缺少已验证构建清单")
    saved = json.loads(manifest.read_text(encoding="utf-8"))
    require(saved == {**identity, "executables": executable_hashes(bins)}, "上游构建身份或可执行摘要不一致")
    # 每次运行独享源码与二进制：把稳定导出复制到本次隔离目录后再运行。
    src = work / "src"
    shutil.copytree(stable, src, symlinks=True,
                    ignore=shutil.ignore_patterns(".zhuye-export", "target"))
    # 上游脚本按 target/debug 约定定位测辅工具。
    dest = src / "target"
    for name in BINS:
        path = executable(dest, name)
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(executable(bins, name), path)
        if EXE and name != "zhuye":
            # 上游个别 Python 测辅夹具用不带扩展名的路径先做 is_file 检查。
            os.link(path, path.with_suffix(""))
    require(executable_hashes(dest) == saved["executables"], "复制后的二进制摘要不一致")
    return Material(src, {**saved, "parent_sha": parent, "sha256": saved["executables"]["zhuye"]})


@contextmanager
def workspace():
    TARGET.mkdir(exist_ok=True)
    require(TARGET.resolve() == TARGET, "临时根目录不能重定向")
    with tempfile.TemporaryDirectory(prefix="av-", dir=TARGET) as root:
        yield Path(root)
