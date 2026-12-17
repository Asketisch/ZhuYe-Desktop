#!/usr/bin/env bash
# gc.sh —— Cargo 1.100+ 智能构建缓存与磁盘甜点治理脚本。
#
# 背景：
#   Cargo 1.100 采用 `target/<profile>/build/<pkg>/<hash>/out/` 布局，不会自动清理：
#   1. 切换 run / check / clippy / test / IDE 特征后同日积攒的旧构建单元 <hash>（如多份 objc2-app-kit）；
#   2. macOS 默认 `split-debuginfo=unpacked` 为 `debug = 0` 外部依赖残留的 `*.rcgu.o` 对象文件；
#   3. 包级 `incremental = true` 下的陈旧会话（`s-*`）或跨仓误生成的外部依赖增量目录；
#   4. `llvm-cov-target/`、`tmp/`、诊断目录及 `release-fast` 增量缓存。
#
# 本脚本默认档（`gc`）为「零痛感热缓存保护」模式：
#   - 仅对 >= GC_MIN_DEDUP_MB（默认 80 MiB）的重型构建单元做同日去重（避免误清中小型/双特征公共依赖触发整树重编）；
#   - `rlib`/`rmeta`/`script` 保留最新 GC_KEEP_HASHES 份（默认 2，同时保住 check 与 clippy/test 热缓存），大型 `bin` 测试可执行文件保留最新 1 份；
#   - 仅保留自有 6 个 crate（gpui / desktop-host / browser-host / browser-ipc / remote-host / remote-ipc）的近期增量缓存并设体积上限；
#   - 清理非自有 crate（debug = 0）在 out/ 中冗余的 *.rcgu.o（不触碰 .rlib/.rmeta 与 .fingerprint，不触发重编）；
#   - 不删除正在使用的最新热单元，保证下次 cargo check/clippy/test 零全量重编。
#
# 用法：
#   bash scripts/gc.sh                    # 默认：智能热保留治理（gc）
#   bash scripts/gc.sh --dry-run          # 仅统计并预览可回收空间，不删除任何文件
#   bash scripts/gc.sh status             # 同 --dry-run，查看当前占用明细
#   bash scripts/gc.sh gc-release-build   # 追加清理 release/release-fast 的 build 中间目录（保留 bundle 与成品二进制）
#   bash scripts/gc.sh gc-deep            # 深度清理全部 {debug,release,release-fast}/build 与 incremental（配合 sccache 回填）
#
# 环境变量：
#   GC_KEEP_HASHES    同包同类型同目标名保留最新几份 hash（默认 2；bin 固定保留 1）
#   GC_MIN_DEDUP_MB   低于该体积 MiB 的构建单元不做同日去重（默认 80）
#   GC_DAYS           超过多少天的冷构建单元强制淘汰（默认 7）
#   GC_INC_DAYS       自有 crate 增量会话 s-* 保留天数（默认 3）
#   GC_INC_MAX_MB     incremental/ 总体积软上限 MiB（默认 1600）

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="$REPO_ROOT/target"

MODE="gc"
DRY_RUN=false
for arg in "$@"; do
  case "$arg" in
    gc|gc-deep|gc-release-build|status) MODE="$arg" ;;
    --dry-run|-n) DRY_RUN=true ;;
    -h|--help)
      sed -n '2,31p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "未知参数: ${arg}（支持 gc / gc-release-build / gc-deep / status / --dry-run）" >&2
      exit 2
      ;;
  esac
done

if [ "$MODE" = "status" ]; then
  MODE="gc"
  DRY_RUN=true
fi

if [ ! -d "$TARGET" ]; then
  echo "target/ 不存在，无需 gc"
  exit 0
fi

export GC_KEEP_HASHES="${GC_KEEP_HASHES:-2}"
export GC_MIN_DEDUP_MB="${GC_MIN_DEDUP_MB:-80}"
export GC_DAYS="${GC_DAYS:-7}"
export GC_INC_DAYS="${GC_INC_DAYS:-3}"
export GC_INC_MAX_MB="${GC_INC_MAX_MB:-1600}"
export GC_MODE="$MODE"
export GC_DRY_RUN="$DRY_RUN"
export GC_TARGET="$TARGET"

python3 - << 'PY'
import os
import re
import shutil
import time
from collections import defaultdict
from pathlib import Path

target = Path(os.environ["GC_TARGET"])
mode = os.environ["GC_MODE"]
dry_run = os.environ["GC_DRY_RUN"] == "true"
keep_hashes = max(1, int(os.environ["GC_KEEP_HASHES"]))
min_dedup_bytes = max(0, int(os.environ["GC_MIN_DEDUP_MB"])) * 1024 * 1024
gc_days = max(1, int(os.environ["GC_DAYS"]))
inc_days = max(1, int(os.environ["GC_INC_DAYS"]))
inc_max_bytes = max(128, int(os.environ["GC_INC_MAX_MB"])) * 1024 * 1024
now = time.time()

OWN_PKGS = {"gpui", "desktop-host", "browser-host", "browser-ipc", "remote-host", "remote-ipc"}
OWN_INC_PREFIXES = ("zhuye_gpui-", "zhuye_desktop_host-", "zhuye_desktop-", "zhuye_browser_host-", "zhuye_browser_ipc-", "zhuye_remote_host-", "zhuye_remote_ipc-")

reclaimed = defaultdict(int)

def dir_size(p: Path) -> int:
    if not p.exists():
        return 0
    if p.is_file() or p.is_symlink():
        try:
            return p.lstat().st_size
        except OSError:
            return 0
    total = 0
    for root, dirs, files in os.walk(p, followlinks=False):
        for name in files:
            fp = os.path.join(root, name)
            try:
                total += os.lstat(fp).st_size
            except OSError:
                pass
    return total

def remove_path(p: Path, bucket: str):
    if not p.exists() and not p.is_symlink():
        return
    sz = dir_size(p)
    reclaimed[bucket] += sz
    if not dry_run:
        if p.is_dir() and not p.is_symlink():
            shutil.rmtree(p, ignore_errors=True)
        else:
            try:
                p.unlink()
            except OSError:
                pass

def fmt_bytes(b: int) -> str:
    for unit in ("B", "KiB", "MiB", "GiB"):
        if b < 1024 or unit == "GiB":
            return f"{b:.1f} {unit}" if unit != "B" else f"{b} B"
        b /= 1024
    return f"{b:.1f} GiB"

def latest_mtime(p: Path) -> float:
    mt = 0.0
    try:
        mt = p.stat().st_mtime
    except OSError:
        return 0.0
    fp_dir = p / "fingerprint"
    if fp_dir.is_dir():
        for child in fp_dir.iterdir():
            try:
                mt = max(mt, child.stat().st_mtime)
            except OSError:
                pass
    return mt

def classify_hash_dir(hdir: Path):
    """按产物类型与目标名归类 Cargo 1.100 build/<pkg>/<hash> 单元，避免误删同包不同产物。"""
    out = hdir / "out"
    if not out.is_dir():
        fp = hdir / "fingerprint"
        if not fp.is_dir() or not any(fp.iterdir()):
            return ("empty", "empty")
        return ("other", "no-out")

    files = []
    try:
        files = [f for f in out.iterdir()]
    except OSError:
        return ("empty", "empty")

    if not files:
        fp = hdir / "fingerprint"
        if not fp.is_dir() or not any(fp.iterdir()):
            return ("empty", "empty")
        return ("other", "empty-out")

    names = [f.name for f in files]
    rlibs = [n for n in names if n.endswith(".rlib")]
    rmetas = [n for n in names if n.endswith(".rmeta")]
    if rlibs:
        stem = re.sub(r"-[0-9a-f]{16}\.rlib$", "", rlibs[0])
        return ("rlib", stem)
    if rmetas:
        stem = re.sub(r"-[0-9a-f]{16}\.rmeta$", "", rmetas[0])
        return ("rmeta", stem)
    if any(n == "build_script_build" or n == "build_script_build.exe" or n.startswith("build_script_build-") for n in names):
        return ("script_bin", "build_script_build")
    if any(n.startswith("lib") and n.endswith(".a") for n in names) or any(n.endswith(".rs") for n in names):
        return ("script_out", "out")

    # 区分测试/示例可执行文件或普通二进制
    for f in files:
        n = f.name
        if n.endswith((".d", ".rcgu.o", ".txt")) or n.startswith("lib"):
            continue
        if f.is_file() and (os.access(f, os.X_OK) or n.endswith(".exe")):
            stem = re.sub(r"-[0-9a-f]{16}(\.exe)?$", "", n)
            return ("bin", stem)
    return ("script_out", "out")

before_total = dir_size(target)

# 1. 临时/诊断/覆盖率与 release-fast 增量目录
for rel in ("llvm-cov-target", "tmp", "timings"):
    p = target / rel
    if p.exists():
        remove_path(p, "diag_and_tmp")
for p in target.glob("exp-*"):
    remove_path(p, "diag_and_tmp")
for p in list(target.glob("release/incremental")) + list(target.glob("release-fast/incremental")) + list(target.glob("*/release/incremental")) + list(target.glob("*/release-fast/incremental")):
    if p.exists():
        remove_path(p, "release_incremental")

# 2. 清理 debug/incremental（仅保留自有 crate 近期会话，且受体积上限约束）
inc_dirs = list(target.glob("debug/incremental")) + list(target.glob("*/debug/incremental"))
if mode == "gc-deep":
    for inc_root in inc_dirs:
        if inc_root.is_dir():
            for child in inc_root.iterdir():
                remove_path(child, "incremental")
else:
    kept_crate_inc = []
    for inc_root in inc_dirs:
        if not inc_root.is_dir():
            continue
        for child in inc_root.iterdir():
            if not child.is_dir():
                continue
            if not child.name.startswith(OWN_INC_PREFIXES):
                remove_path(child, "ext_incremental")
                continue
            # 同一 crate 目录内部仅清理过期 s-* 会话（至少保留最新 1 个）
            sessions = [s for s in child.iterdir() if s.is_dir() and s.name.startswith("s-")]
            sessions.sort(key=lambda s: s.stat().st_mtime, reverse=True)
            for idx, s in enumerate(sessions):
                age_days = (now - s.stat().st_mtime) / 86400.0
                if idx >= 2 or (idx >= 1 and age_days > inc_days):
                    remove_path(s, "stale_inc_session")
            kept_crate_inc.append((latest_mtime(child), child))
    # 若留存的自有增量目录总量仍超 GC_INC_MAX_MB，按最旧淘汰（仍尽量留最新 2 个）
    kept_crate_inc.sort(key=lambda x: x[0], reverse=True)
    running_inc = sum(dir_size(c) for _, c in kept_crate_inc)
    for idx in range(len(kept_crate_inc) - 1, 1, -1):
        if running_inc <= inc_max_bytes:
            break
        _, c = kept_crate_inc[idx]
        sz = dir_size(c)
        remove_path(c, "inc_lru_cap")
        running_inc -= sz

# 3. 清理 build/<pkg>/<hash> 单元
build_roots = list(target.glob("*/build")) + list(target.glob("*/*/build"))
if mode == "gc-deep":
    for br in build_roots:
        if br.is_dir():
            remove_path(br, "deep_build")
elif mode == "gc-release-build":
    for br in list(target.glob("release/build")) + list(target.glob("release-fast/build")) + list(target.glob("*/release/build")) + list(target.glob("*/release-fast/build")):
        if br.is_dir():
            remove_path(br, "release_build")

if mode in ("gc", "gc-release-build"):
    for br in build_roots:
        if not br.is_dir():
            continue
        is_release_tree = br.parent.name in ("release", "release-fast")
        if mode == "gc-release-build" and is_release_tree:
            continue
        for pkg_dir in list(br.iterdir()):
            if not pkg_dir.is_dir():
                continue
            pkg_name = pkg_dir.name
            buckets = defaultdict(list)
            for hdir in list(pkg_dir.iterdir()):
                if not hdir.is_dir():
                    continue
                kind, stem = classify_hash_dir(hdir)
                if kind == "empty":
                    remove_path(hdir, "empty_hash")
                    continue
                buckets[(kind, stem)].append((latest_mtime(hdir), hdir))

            for (kind, stem), items in buckets.items():
                items.sort(key=lambda x: x[0], reverse=True)
                limit = 1 if (kind == "bin" or (pkg_name == "cef-dll-sys" and kind == "script_out")) else keep_hashes
                for idx, (mt, hdir) in enumerate(items):
                    age_days = (now - mt) / 86400.0
                    h_size = dir_size(hdir)
                    # 按同包同类型同目标名保留最新 limit 份；仅对 >= GC_MIN_DEDUP_MB 的重型单元做同日去重
                    if idx >= limit and (h_size >= min_dedup_bytes or age_days > gc_days):
                        remove_path(hdir, "dup_hash")
                        continue
                    # 非自有包且外部残留 *.rcgu.o（debug=0，代码已打入 .rlib，不触发重编）
                    if pkg_name not in OWN_PKGS and kind in ("rlib", "script_out", "other"):
                        out_dir = hdir / "out"
                        if out_dir.is_dir():
                            for f in out_dir.iterdir():
                                if f.name.endswith(".rcgu.o"):
                                    remove_path(f, "ext_rcgu_o")
                    # 超过 GC_DAYS 的极冷非最新产物（至少留最新 1 份热缓存）
                    if idx > 0 and age_days > gc_days:
                        remove_path(hdir, "cold_unit")

            if not dry_run and pkg_dir.is_dir() and not any(pkg_dir.iterdir()):
                try:
                    pkg_dir.rmdir()
                except OSError:
                    pass

total_reclaimed = sum(reclaimed.values())
prefix = "[dry-run 预览]" if dry_run else "✅"
print(f"{prefix} gc({mode}) 完成 | 清理前: {fmt_bytes(before_total)} | 预计/实际回收: {fmt_bytes(total_reclaimed)} | 清理后约: {fmt_bytes(max(0, before_total - total_reclaimed))}")
for k, v in sorted(reclaimed.items(), key=lambda kv: -kv[1]):
    if v > 0:
        print(f"  - {k:<18}: {fmt_bytes(v)}")
PY
