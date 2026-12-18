#!/usr/bin/env bash
# fetch-builtin-plugins.sh —— 按 plugins/builtin-plugins.toml（或命令行清单）
# 从官方插件独立仓库（默认 Asketisch/ZhuYe-Plugins）下载预编译插件发布包、
# 校验 SHA-256 并安全解包到指定暂存目录，供 scripts/build.sh 打入各平台安装包。
#
# 用法：
#   bash scripts/fetch-builtin-plugins.sh --target=aarch64-apple-darwin --out-dir=target/builtin-plugins
#   bash scripts/fetch-builtin-plugins.sh --target=x86_64-pc-windows-msvc --plugins=kms,shell --out-dir=/tmp/out
#   bash scripts/fetch-builtin-plugins.sh --dry-run

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MANIFEST_PATH="${REPO_ROOT}/plugins/builtin-plugins.toml"
OUT_DIR=""
TARGET_TRIPLE=""
PLUGINS_CSV=""
REPO_OVERRIDE="${ZHUYE_PLUGIN_REPO:-}"
CATALOG_TAG_OVERRIDE="${ZHUYE_PLUGIN_CATALOG_TAG:-}"
MIRROR_PREFIX="${ZHUYE_GITHUB_PROXY:-}"
BASE_URL=""
INDEX_FILE=""
OFFLINE=false
DRY_RUN=false

usage() {
  cat <<EOF
Usage: bash scripts/fetch-builtin-plugins.sh --target=TRIPLE --out-dir=DIR [options]

Options:
  --target=TRIPLE        Rust target triple (e.g. aarch64-apple-darwin, x86_64-pc-windows-msvc)
  --out-dir=DIR          Output directory receiving unpacked <plugin>/ trees
  --plugins=LIST         Comma-separated plugin names (or 'none' for empty); overrides manifest
  --manifest=PATH        Path to builtin-plugins.toml (default: plugins/builtin-plugins.toml)
  --repo=OWNER/NAME      GitHub repo override (default: Asketisch/ZhuYe-Plugins)
  --catalog-tag=TAG      Catalog release tag override (default: catalog)
  --mirror=URL_PREFIX    GitHub mirror prefix (e.g. https://gh-proxy.com/)
  --base-url=URL         Direct release base URL for local tests/mirrors (expects <url>/<tag>/<asset> or <url>/<asset>)
  --index-file=PATH      Local plugins-index.json file path override
  --offline              Fail instead of hitting network if plugins list is non-empty without local index/cache
  --dry-run              Print planned downloads without writing files
  -h, --help             Show this help
EOF
}

while [ $# -gt 0 ]; do
  arg="$1"
  case "$arg" in
    --target=*)      TARGET_TRIPLE="${arg#--target=}" ;;
    --target)        TARGET_TRIPLE="${2:?--target requires a value}"; shift ;;
    --out-dir=*)     OUT_DIR="${arg#--out-dir=}" ;;
    --out-dir)       OUT_DIR="${2:?--out-dir requires a value}"; shift ;;
    --plugins=*)     PLUGINS_CSV="${arg#--plugins=}" ;;
    --plugins)       PLUGINS_CSV="${2:?--plugins requires a value}"; shift ;;
    --manifest=*)    MANIFEST_PATH="${arg#--manifest=}" ;;
    --manifest)      MANIFEST_PATH="${2:?--manifest requires a value}"; shift ;;
    --repo=*)        REPO_OVERRIDE="${arg#--repo=}" ;;
    --repo)          REPO_OVERRIDE="${2:?--repo requires a value}"; shift ;;
    --catalog-tag=*) CATALOG_TAG_OVERRIDE="${arg#--catalog-tag=}" ;;
    --catalog-tag)   CATALOG_TAG_OVERRIDE="${2:?--catalog-tag requires a value}"; shift ;;
    --mirror=*)      MIRROR_PREFIX="${arg#--mirror=}" ;;
    --mirror)        MIRROR_PREFIX="${2:?--mirror requires a value}"; shift ;;
    --base-url=*)    BASE_URL="${arg#--base-url=}" ;;
    --base-url)      BASE_URL="${2:?--base-url requires a value}"; shift ;;
    --index-file=*)  INDEX_FILE="${arg#--index-file=}" ;;
    --index-file)    INDEX_FILE="${2:?--index-file requires a value}"; shift ;;
    --offline)       OFFLINE=true ;;
    --dry-run)       DRY_RUN=true ;;
    -h|--help)       usage; exit 0 ;;
    *)
      echo "ERROR: unknown arg: $arg (use --help)" >&2
      exit 1
      ;;
  esac
  shift
done

command -v python3 >/dev/null 2>&1 || {
  echo "ERROR: fetch-builtin-plugins.sh 需要 python3" >&2
  exit 1
}

python3 - \
  "$MANIFEST_PATH" \
  "$OUT_DIR" \
  "$TARGET_TRIPLE" \
  "$PLUGINS_CSV" \
  "$REPO_OVERRIDE" \
  "$CATALOG_TAG_OVERRIDE" \
  "$MIRROR_PREFIX" \
  "$BASE_URL" \
  "$INDEX_FILE" \
  "$([ "$OFFLINE" = true ] && echo 1 || echo 0)" \
  "$([ "$DRY_RUN" = true ] && echo 1 || echo 0)" <<'PY'
import hashlib
import json
import os
import pathlib
import posixpath
import re
import shutil
import stat
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
import zipfile

# Windows 控制台默认 cp1252/cp936 编码，直接 print 中文会抛 UnicodeEncodeError；
# 统一把 stdout/stderr 重配为 UTF-8，保证 runners（en-US 为 cp1252）上可正常输出。
try:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
except (AttributeError, ValueError):
    pass

(
    manifest_path_raw,
    out_dir_raw,
    target_triple,
    plugins_csv,
    repo_override,
    catalog_tag_override,
    mirror_prefix,
    base_url,
    index_file_raw,
    offline_flag,
    dry_run_flag,
) = sys.argv[1:12]

offline = offline_flag == "1"
dry_run = dry_run_flag == "1"


def parse_toml_light(text: str) -> dict:
    try:
        import tomllib  # Python 3.11+

        return tomllib.loads(text)
    except Exception:
        pass

    data: dict = {"source": {}, "plugins": [], "overrides": {}}
    section = ""
    lines = text.splitlines()
    idx = 0
    while idx < len(lines):
        raw = lines[idx]
        idx += 1
        # 去除整行或行尾简单注释（仅在非引号内）
        line = ""
        in_quote = None
        for ch in raw:
            if ch in ('"', "'") and in_quote is None:
                in_quote = ch
                line += ch
            elif ch == in_quote:
                in_quote = None
                line += ch
            elif ch == "#" and in_quote is None:
                break
            else:
                line += ch
        line = line.strip()
        if not line:
            continue
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1].strip()
            if section.startswith("overrides."):
                ov_name = section[len("overrides.") :].strip().strip('"').strip("'")
                data["overrides"].setdefault(ov_name, {})
            continue
        if "=" not in line:
            continue
        key, val = [x.strip() for x in line.split("=", 1)]
        while val.startswith("[") and "]" not in val and idx < len(lines):
            next_raw = lines[idx]
            idx += 1
            val += " " + next_raw.split("#", 1)[0].strip()
        if val.startswith("[") and val.endswith("]"):
            inner = val[1:-1].strip()
            parsed_val = (
                [x.strip().strip('"').strip("'") for x in inner.split(",") if x.strip()]
                if inner
                else []
            )
        else:
            parsed_val = val.strip('"').strip("'")

        if section == "source":
            data["source"][key] = parsed_val
        elif section.startswith("overrides."):
            ov_name = section[len("overrides.") :].strip().strip('"').strip("'")
            data["overrides"].setdefault(ov_name, {})[key] = parsed_val
        else:
            data[key] = parsed_val
    return data


manifest_data: dict = {}
manifest_path = pathlib.Path(manifest_path_raw)
if manifest_path.is_file():
    manifest_data = parse_toml_light(manifest_path.read_text(encoding="utf-8"))

source_cfg = manifest_data.get("source") or {}
repo = (repo_override or source_cfg.get("repo") or "Asketisch/ZhuYe-Plugins").strip()
catalog_tag = (catalog_tag_override or source_cfg.get("catalog_tag") or "catalog").strip()
overrides = manifest_data.get("overrides") or {}

if plugins_csv:
    if plugins_csv.strip().lower() in ("none", "-"):
        wanted = []
    else:
        wanted = [x.strip() for x in plugins_csv.split(",") if x.strip()]
else:
    wanted = [str(x).strip() for x in (manifest_data.get("plugins") or []) if str(x).strip()]

if not wanted:
    if out_dir_raw and not dry_run:
        pathlib.Path(out_dir_raw).mkdir(parents=True, exist_ok=True)
    print(f"[builtin-plugins] 未声明内置插件，跳过拉取（manifest: {manifest_path}）")
    sys.exit(0)

if not target_triple:
    print("ERROR: 声明了内置插件但未传 --target=<triple>", file=sys.stderr)
    sys.exit(1)

if not out_dir_raw and not dry_run:
    print("ERROR: 需要指定 --out-dir", file=sys.stderr)
    sys.exit(1)


def build_candidates(tag: str, filename: str) -> list[str]:
    if base_url:
        b = base_url.rstrip("/")
        return [f"{b}/{tag}/{filename}", f"{b}/{filename}"]
    gh = f"https://github.com/{repo}/releases/download/{tag}/{filename}"
    cands: list[str] = []
    if mirror_prefix:
        m = mirror_prefix.rstrip("/")
        cands.append(f"{m}/{gh}")
    else:
        cands.append(f"https://gh-proxy.com/{gh}")
    cands.append(gh)
    return cands


def fetch_bytes(urls: list[str], label: str) -> bytes:
    if offline:
        raise RuntimeError(f"--offline 模式下无法联网获取 {label}")
    errors = []
    for url in urls:
        req = urllib.request.Request(
            url,
            headers={"User-Agent": "ZhuYe-Desktop-Build/1.0"},
        )
        try:
            with urllib.request.urlopen(req, timeout=60) as resp:
                if resp.status == 200:
                    data = resp.read()
                    # 防护代理返回 HTML 错误页被误当文本或压缩包
                    if data[:15].lstrip().lower().startswith((b"<!doctype html", b"<html")):
                        errors.append(f"{url}: 代理返回 HTML 错误页")
                        continue
                    return data
                errors.append(f"{url}: HTTP {resp.status}")
        except (urllib.error.URLError, TimeoutError, OSError) as exc:
            errors.append(f"{url}: {exc}")
    raise RuntimeError(f"获取 {label} 失败: {'; '.join(errors)}")


def parse_sha256sums(text: str) -> dict[str, str]:
    out: dict[str, str] = {}
    for raw_line in text.splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            continue
        digest = parts[0].strip().lower()
        fname = parts[1].strip().lstrip("*")
        if len(digest) != 64 or not all(c in "0123456789abcdef" for c in digest):
            continue
        if not fname or "/" in fname or "\\" in fname or ".." in fname:
            continue
        out[fname] = digest
    return out


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().lower()


if dry_run:
    print(
        f"[dry-run] builtin-plugins repo={repo} catalog={catalog_tag} target={target_triple} "
        f"plugins={','.join(wanted)} out={out_dir_raw or '<none>'}"
    )
    sys.exit(0)

# 1. 读取并校验 plugins-index.json
if index_file_raw:
    index_bytes = pathlib.Path(index_file_raw).read_bytes()
else:
    index_bytes = fetch_bytes(
        build_candidates(catalog_tag, "plugins-index.json"),
        f"{catalog_tag}/plugins-index.json",
    )
    try:
        cat_sums_raw = fetch_bytes(
            build_candidates(catalog_tag, "SHA256SUMS.txt"),
            f"{catalog_tag}/SHA256SUMS.txt",
        )
        cat_sums = parse_sha256sums(cat_sums_raw.decode("utf-8", errors="replace"))
        expected_idx_sha = cat_sums.get("plugins-index.json")
        if expected_idx_sha:
            actual_idx_sha = sha256_bytes(index_bytes)
            if actual_idx_sha != expected_idx_sha:
                raise RuntimeError(
                    f"plugins-index.json SHA-256 不匹配: expected={expected_idx_sha} actual={actual_idx_sha}"
                )
    except RuntimeError as exc:
        if "SHA-256 不匹配" in str(exc):
            raise

index_doc = json.loads(index_bytes.decode("utf-8"))
by_key: dict[str, dict] = {}
for p in index_doc.get("plugins") or []:
    if p.get("dir"):
        by_key[p["dir"]] = p
    if p.get("name"):
        by_key[p["name"]] = p


def safe_rel_parts(raw_name: str) -> list[str]:
    norm = raw_name.replace("\\", "/").strip("/")
    if not norm or norm == ".":
        return []
    parts = [x for x in posixpath.normpath(norm).split("/") if x and x != "."]
    if norm.startswith("/") or ".." in parts:
        raise RuntimeError(f"拒绝不安全归档路径（Zip-Slip 防护）: {raw_name}")
    return parts


def extract_verified_archive(archive_path: pathlib.Path, unpack_dir: pathlib.Path, is_zip: bool) -> None:
    if is_zip:
        with zipfile.ZipFile(archive_path, "r") as zf:
            for info in zf.infolist():
                mode = (info.external_attr >> 16) & 0o170000
                if mode == 0o120000:
                    raise RuntimeError(f"拒绝解压包含符号链接的 Zip 条目: {info.filename}")
                parts = safe_rel_parts(info.filename)
                if not parts:
                    continue
                dest = unpack_dir.joinpath(*parts)
                if info.is_dir():
                    dest.mkdir(parents=True, exist_ok=True)
                else:
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    with zf.open(info, "r") as src, open(dest, "wb") as dst:
                        shutil.copyfileobj(src, dst)
                    perm = (info.external_attr >> 16) & 0o777
                    if perm & 0o111:
                        os.chmod(dest, perm | 0o755)
    else:
        with tarfile.open(archive_path, "r:gz") as tf:
            for member in tf.getmembers():
                if member.issym() or member.islnk() or member.ischr() or member.isblk() or member.isfifo():
                    raise RuntimeError(f"拒绝解压包含符号链接/特殊节点的 Tar 条目: {member.name}")
                parts = safe_rel_parts(member.name)
                if not parts:
                    continue
                dest = unpack_dir.joinpath(*parts)
                if member.isdir():
                    dest.mkdir(parents=True, exist_ok=True)
                elif member.isfile():
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    src = tf.extractfile(member)
                    if src is None:
                        continue
                    with src, open(dest, "wb") as dst:
                        shutil.copyfileobj(src, dst)
                    if member.mode & 0o111:
                        os.chmod(dest, (member.mode & 0o777) | 0o755)


def locate_plugin_root(unpack_dir: pathlib.Path, plugin_name: str) -> pathlib.Path:
    if (unpack_dir / "plugin.toml").is_file() or (unpack_dir / ".claude-plugin" / "plugin.json").is_file():
        return unpack_dir
    named = unpack_dir / plugin_name
    if (named / "plugin.toml").is_file() or (named / ".claude-plugin" / "plugin.json").is_file():
        return named
    dirs = [d for d in unpack_dir.iterdir() if d.is_dir()]
    if len(dirs) == 1 and ((dirs[0] / "plugin.toml").is_file() or (dirs[0] / ".claude-plugin" / "plugin.json").is_file()):
        return dirs[0]
    raise RuntimeError(f"解压后的插件 {plugin_name} 缺少 plugin.toml")


out_dir = pathlib.Path(out_dir_raw)
out_dir.mkdir(parents=True, exist_ok=True)

with tempfile.TemporaryDirectory(prefix="zhuye-builtin-fetch-") as tmp_raw:
    tmp_dir = pathlib.Path(tmp_raw)
    for req_name in wanted:
        entry = by_key.get(req_name)
        if not entry:
            raise RuntimeError(f"plugins-index.json 中未找到声明的内置插件: {req_name}")
        hosts = entry.get("hosts") or []
        if hosts and "desktop" not in hosts:
            raise RuntimeError(f"插件 {req_name} 的 hosts={hosts} 不支持 desktop")
        declared_targets = entry.get("targets") or []
        if declared_targets and target_triple not in declared_targets:
            raise RuntimeError(
                f"插件 {req_name} 不支持目标架构 {target_triple}（declared: {declared_targets}）"
            )

        ov = overrides.get(req_name) or {}
        plugin_name = str(entry.get("name") or req_name)
        version = str(ov.get("version") or entry.get("version") or "0.1.0")
        release_tag = str(ov.get("release_tag") or entry.get("release_tag") or f"{plugin_name}-v{version}")
        has_zip = bool(entry.get("has_zip", True))
        prefer_zip = ("windows" in target_triple) and has_zip
        ext = "zip" if prefer_zip else "tar.gz"

        # 若索引声明了精确资产名，优先选用匹配的资产名
        asset_name = f"zhuye-plugin-{plugin_name}-{version}-{target_triple}.{ext}"
        for asset in entry.get("assets") or []:
            if asset.get("target") == target_triple and asset.get("ext") == ext and asset.get("file"):
                asset_name = str(asset["file"])
                break

        expected_sha = None
        try:
            sums_bytes = fetch_bytes(
                build_candidates(release_tag, "SHA256SUMS.txt"),
                f"{release_tag}/SHA256SUMS.txt",
            )
            sums_map = parse_sha256sums(sums_bytes.decode("utf-8", errors="replace"))
            expected_sha = sums_map.get(asset_name)
        except RuntimeError:
            expected_sha = None

        if not expected_sha:
            sidecar_bytes = fetch_bytes(
                build_candidates(release_tag, f"{asset_name}.sha256"),
                f"{release_tag}/{asset_name}.sha256",
            )
            sidecar_map = parse_sha256sums(sidecar_bytes.decode("utf-8", errors="replace"))
            expected_sha = sidecar_map.get(asset_name)

        if not expected_sha:
            raise RuntimeError(f"未找到 {release_tag}/{asset_name} 的 SHA-256 校验和，拒绝无校验安装")

        archive_bytes = fetch_bytes(
            build_candidates(release_tag, asset_name),
            f"{release_tag}/{asset_name}",
        )
        actual_sha = sha256_bytes(archive_bytes)
        if actual_sha != expected_sha:
            raise RuntimeError(
                f"{asset_name} SHA-256 校验失败: expected={expected_sha} actual={actual_sha}"
            )

        archive_file = tmp_dir / asset_name
        archive_file.write_bytes(archive_bytes)
        unpack_dir = tmp_dir / f"unpack-{plugin_name}"
        unpack_dir.mkdir(parents=True, exist_ok=True)
        extract_verified_archive(archive_file, unpack_dir, ext == "zip")
        plugin_root = locate_plugin_root(unpack_dir, plugin_name)

        dest_plugin_dir = out_dir / plugin_name
        if dest_plugin_dir.exists():
            shutil.rmtree(dest_plugin_dir)
        shutil.copytree(plugin_root, dest_plugin_dir)

        bin_dir = dest_plugin_dir / "bin"
        if bin_dir.is_dir():
            for p in bin_dir.rglob("*"):
                if p.is_file() and os.name != "nt":
                    p.chmod(p.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

        (dest_plugin_dir / ".zhuye-builtin-meta.json").write_text(
            json.dumps(
                {
                    "name": plugin_name,
                    "version": version,
                    "release_tag": release_tag,
                    "asset": asset_name,
                    "sha256": actual_sha,
                    "target": target_triple,
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        print(f"[builtin-plugins] staged {plugin_name}@{version} ({target_triple}) -> {dest_plugin_dir}")
PY
