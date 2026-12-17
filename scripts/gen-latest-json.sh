#!/usr/bin/env bash
# gen-latest-json.sh —— 为纯 Rust GPUI 多平台发布产物生成 latest.json 更新清单。
#
# 用法：
#   bash scripts/gen-latest-json.sh [--require-formats=dmg,deb,appimage,setup,msi] <assets_dir> <version> <repo_slug> [out_json]
#
# 说明：
#   - 遍历 <assets_dir> 下各平台原生包（macOS arm64/x86_64 .dmg、Linux x86_64/arm64 .AppImage/.deb、Windows x64/arm64 -setup.exe/.msi/.exe）
#   - 计算每个安装包的 SHA-256 与字节大小，输出各平台主安装包与分格式 packages 映射
#   - 对六个目标架构（darwin-arm64 / darwin-x86_64 / linux-x86_64 / linux-arm64 / windows-x86_64 / windows-arm64）强校验：任一缺失即失败退出，同时写入 darwin-aarch64 / linux-aarch64 / windows-aarch64 兼容别名

set -euo pipefail

REQUIRE_FORMATS=""

usage() {
  cat <<'EOF'
Usage: bash scripts/gen-latest-json.sh [options] <assets_dir> <version> <repo_slug> [out_json]

Options:
  --require-formats=LIST   Comma-separated required formats (e.g. dmg,deb,appimage,setup,msi)
  -h, --help               Show this help
EOF
}

POSITIONAL=()
while [ $# -gt 0 ]; do
  arg="$1"
  case "$arg" in
    --require-formats)
      REQUIRE_FORMATS="${2:?--require-formats requires a value}"
      shift
      ;;
    --require-formats=*)
      REQUIRE_FORMATS="${arg#--require-formats=}"
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    --)
      shift
      while [ $# -gt 0 ]; do
        POSITIONAL+=("$1")
        shift
      done
      break
      ;;
    -*)
      echo "ERROR: 未知参数: ${arg}" >&2
      usage >&2
      exit 2
      ;;
    *)
      POSITIONAL+=("$arg")
      ;;
  esac
  shift
done

if [ "${#POSITIONAL[@]}" -lt 3 ] || [ "${#POSITIONAL[@]}" -gt 4 ]; then
  usage >&2
  exit 2
fi

ASSETS_DIR="${POSITIONAL[0]}"
RAW_VERSION="${POSITIONAL[1]}"
REPO_SLUG="${POSITIONAL[2]}"
OUT_JSON="${POSITIONAL[3]:-${ASSETS_DIR}/latest.json}"
VERSION="${RAW_VERSION#v}"

if [ ! -d "$ASSETS_DIR" ]; then
  echo "ERROR: 产物目录不存在: ${ASSETS_DIR}" >&2
  exit 1
fi

command -v python3 >/dev/null 2>&1 || {
  echo "ERROR: 需要 python3 来生成并校验 latest.json" >&2
  exit 1
}

python3 - "$ASSETS_DIR" "$VERSION" "$REPO_SLUG" "$OUT_JSON" "$REQUIRE_FORMATS" <<'PY'
import datetime
import hashlib
import json
import os
import pathlib
import sys
import urllib.parse

assets_dir = pathlib.Path(sys.argv[1])
version = sys.argv[2]
repo_slug = sys.argv[3].strip("/")
out_json = pathlib.Path(sys.argv[4])
require_formats = [f.strip().lower() for f in sys.argv[5].split(",") if f.strip()]

if not version or not repo_slug:
    print("ERROR: version 与 repo_slug 均不能为空", file=sys.stderr)
    sys.exit(2)

tag = f"v{version}"
base_url = f"https://github.com/{repo_slug}/releases/download/{tag}"

ignored_names = {out_json.name, "latest.json", "SHA256SUMS.txt"}
all_files = []
for root, _, filenames in os.walk(assets_dir):
    rel_depth = len(pathlib.Path(root).relative_to(assets_dir).parts)
    if rel_depth > 3:
        continue
    for fname in sorted(filenames):
        if fname in ignored_names or fname.endswith((".sig", ".sha256", ".txt", ".json", ".md")):
            continue
        all_files.append(pathlib.Path(root) / fname)


def file_meta(path: pathlib.Path, fmt: str) -> dict:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    filename = path.name
    return {
        "format": fmt,
        "filename": filename,
        "url": f"{base_url}/{urllib.parse.quote(filename)}",
        "sha256": h.hexdigest(),
        "size": path.stat().st_size,
    }


def pick_match(exact_names, fallback_pred):
    by_name = {p.name: p for p in all_files}
    for name in exact_names:
        if name in by_name:
            return by_name[name]
    matches = [p for p in all_files if fallback_pred(p.name)]
    if matches:
        return matches[0]
    return None


def make_platform_entry(ordered_pkgs: list[tuple[str, pathlib.Path | None]]) -> dict | None:
    packages = {}
    primary = None
    for fmt, path in ordered_pkgs:
        if path is None:
            continue
        meta = file_meta(path, fmt)
        packages[fmt] = {
            "filename": meta["filename"],
            "url": meta["url"],
            "sha256": meta["sha256"],
            "size": meta["size"],
        }
        if primary is None:
            primary = meta
    if primary is None:
        return None
    return {
        "format": primary["format"],
        "url": primary["url"],
        "sha256": primary["sha256"],
        "size": primary["size"],
        "packages": packages,
    }


def has_win_arch_token(filename: str, arch: str) -> bool:
    low = filename.lower()
    is_x64 = any(t in low for t in ("_x64-", "_x64.", "_x64_", "_x86_64-", "_x86_64.", "_x86_64_"))
    is_x86 = (not is_x64) and any(
        t in low for t in ("_x86-", "_x86.", "_x86_", "_i686-", "_i686.", "_i686_")
    )
    is_arm64 = any(
        t in low for t in ("_arm64-", "_arm64.", "_arm64_", "_aarch64-", "_aarch64.", "_aarch64_")
    )
    if arch == "x64":
        return is_x64
    if arch == "x86":
        return is_x86
    if arch == "arm64":
        return is_arm64
    return False


def pick_windows_assets(arch: str, exact_base_tokens: tuple[str, ...]) -> tuple[
    pathlib.Path | None, pathlib.Path | None, pathlib.Path | None
]:
    setup_names = [f"ZhuYe_{version}_{tok}-setup.exe" for tok in exact_base_tokens]
    msi_names = []
    for tok in exact_base_tokens:
        msi_names.extend([f"ZhuYe_{version}_{tok}_en-US.msi", f"ZhuYe_{version}_{tok}.msi"])
    exe_names = [f"ZhuYe_{version}_{tok}.exe" for tok in exact_base_tokens]
    if arch == "x64":
        exe_names.append("zhuye-desktop.exe")

    setup_pkg = pick_match(
        setup_names,
        lambda n: n.endswith("-setup.exe") and has_win_arch_token(n, arch),
    )
    msi_pkg = pick_match(
        msi_names,
        lambda n: n.endswith(".msi") and has_win_arch_token(n, arch),
    )
    exe_pkg = pick_match(
        exe_names,
        lambda n: n.endswith(".exe") and not n.endswith("-setup.exe") and has_win_arch_token(n, arch),
    )
    return setup_pkg, msi_pkg, exe_pkg


darwin_arm64_dmg = pick_match(
    [f"ZhuYe_{version}_arm64.dmg", f"ZhuYe_{version}_aarch64.dmg", f"ZhuYe_{version}_universal.dmg"],
    lambda n: n.endswith(".dmg") and any(k in n.lower() for k in ("_arm64", "_aarch64", "_universal")),
)
darwin_x64_dmg = pick_match(
    [f"ZhuYe_{version}_x86_64.dmg", f"ZhuYe_{version}_x64.dmg", f"ZhuYe_{version}_universal.dmg"],
    lambda n: n.endswith(".dmg") and any(k in n.lower() for k in ("_x86_64", "_x64", "_universal")),
)
linux_appimage = pick_match(
    [f"ZhuYe_{version}_x86_64.AppImage", f"ZhuYe_{version}_amd64.AppImage"],
    lambda n: n.endswith(".AppImage") and not any(k in n.lower() for k in ("arm64", "aarch64")),
)
linux_deb = pick_match(
    [f"zhuye-desktop_{version}_amd64.deb", f"zhuye-desktop_{version}_x86_64.deb"],
    lambda n: n.endswith(".deb") and not any(k in n.lower() for k in ("arm64", "aarch64")),
)
linux_arm64_appimage = pick_match(
    [f"ZhuYe_{version}_aarch64.AppImage", f"ZhuYe_{version}_arm64.AppImage"],
    lambda n: n.endswith(".AppImage") and any(k in n.lower() for k in ("arm64", "aarch64")),
)
linux_arm64_deb = pick_match(
    [f"zhuye-desktop_{version}_arm64.deb", f"zhuye-desktop_{version}_aarch64.deb"],
    lambda n: n.endswith(".deb") and any(k in n.lower() for k in ("arm64", "aarch64")),
)
win_x64_setup, win_x64_msi, win_x64_exe = pick_windows_assets("x64", ("x64", "x86_64"))
win_arm64_setup, win_arm64_msi, win_arm64_exe = pick_windows_assets("arm64", ("arm64", "aarch64"))

platforms = {}
for plat_key, candidates in (
    ("darwin-arm64", [("dmg", darwin_arm64_dmg)]),
    ("darwin-x86_64", [("dmg", darwin_x64_dmg)]),
    ("linux-x86_64", [("appimage", linux_appimage), ("deb", linux_deb)]),
    ("linux-arm64", [("appimage", linux_arm64_appimage), ("deb", linux_arm64_deb)]),
    ("windows-x86_64", [("setup", win_x64_setup), ("msi", win_x64_msi), ("exe", win_x64_exe)]),
    ("windows-arm64", [("setup", win_arm64_setup), ("msi", win_arm64_msi), ("exe", win_arm64_exe)]),
):
    entry = make_platform_entry(candidates)
    if entry is not None:
        platforms[plat_key] = entry

# 兼容别名：macOS 写入 darwin-aarch64，Linux 写入 linux-aarch64，Windows 写入 windows-aarch64，指向同一产物。
for primary_key, alias_key in (
    ("darwin-arm64", "darwin-aarch64"),
    ("linux-arm64", "linux-aarch64"),
    ("windows-arm64", "windows-aarch64"),
):
    if primary_key in platforms:
        platforms[alias_key] = dict(platforms[primary_key])

required_platforms = (
    "darwin-arm64",
    "darwin-x86_64",
    "linux-x86_64",
    "linux-arm64",
    "windows-x86_64",
    "windows-arm64",
)
missing_platforms = [p for p in required_platforms if p not in platforms]
if missing_platforms:
    found = [p.name for p in all_files]
    print(
        f"ERROR: 缺少发布平台产物: {', '.join(missing_platforms)} (在 {assets_dir} 找到: {found})",
        file=sys.stderr,
    )
    sys.exit(1)

format_expectations = {
    "dmg": [("darwin-arm64", "dmg"), ("darwin-x86_64", "dmg")],
    "deb": [("linux-x86_64", "deb"), ("linux-arm64", "deb")],
    "appimage": [("linux-x86_64", "appimage"), ("linux-arm64", "appimage")],
    "setup": [
        ("windows-x86_64", "setup"),
        ("windows-arm64", "setup"),
    ],
    "msi": [
        ("windows-x86_64", "msi"),
        ("windows-arm64", "msi"),
    ],
    "exe": [
        ("windows-x86_64", "exe"),
        ("windows-arm64", "exe"),
    ],
}
missing_formats = []
for fmt in require_formats:
    if fmt not in format_expectations:
        print(f"ERROR: 未知必需打包格式 '{fmt}'", file=sys.stderr)
        sys.exit(2)
    for plat_key, pkg_fmt in format_expectations[fmt]:
        if pkg_fmt not in platforms.get(plat_key, {}).get("packages", {}):
            missing_formats.append(f"{plat_key}:{pkg_fmt}")

if missing_formats:
    print(
        f"ERROR: 缺少必需发布格式: {', '.join(missing_formats)}",
        file=sys.stderr,
    )
    sys.exit(1)

manifest = {
    "version": version,
    "tag": tag,
    "notes": f"ZhuYe Desktop {tag}",
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": platforms,
}

out_json.parent.mkdir(parents=True, exist_ok=True)
tmp_out = out_json.with_suffix(".json.tmp")
tmp_out.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
tmp_out.replace(out_json)

summary = ", ".join(
    f"{k}=[{','.join(platforms[k]['packages'].keys())}]"
    for k in required_platforms
)
print(f"generated {out_json} (v{version}: {summary})")
PY
