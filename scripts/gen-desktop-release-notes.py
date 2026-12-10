#!/usr/bin/env python3
"""为 ZhuYe-Desktop 生成结构化 GitHub Release 下载矩阵正文（Fail-Closed）。

参照上游 `zhuye-agent/scripts/gen_release_notes.py` 的结构化矩阵与缺包阻断理念：
- `--mode desktop`：消费 `latest.json` 与 `release-assets/` 真实安装包，校验 5 大桌面目标产物齐备后生成多平台下载表；
- `--mode browser-runtime`：消费 `browser-runtime-manifest.json` 与 `runtime-assets/`，校验 5 大 CEF OSR 扩展包齐备后生成下载表。
若任何预期归档缺失或文件名不匹配，立即以非零退出码阻断发布，避免发出带 404 链接的 Release。
"""

from __future__ import annotations

import argparse
import json
import pathlib
import sys
import urllib.parse

DESKTOP_PLATFORM_SPECS: list[tuple[str, str, str, tuple[str, ...]]] = [
    ("darwin-arm64", "macOS (`arm64` / Apple Silicon)", "dmg", ()),
    ("darwin-x86_64", "macOS (`x86_64` / Intel)", "dmg", ()),
    ("windows-x86_64", "Windows (`x64`)", "setup", ("msi", "exe")),
    ("windows-arm64", "Windows (`arm64`)", "setup", ("msi", "exe")),
    ("linux-x86_64", "Linux (`x86_64`)", "appimage", ("deb",)),
]

BROWSER_PLATFORM_SPECS: list[tuple[str, str]] = [
    ("macosarm64", "macOS (`arm64` / Apple Silicon)"),
    ("macosx64", "macOS (`x86_64` / Intel)"),
    ("windows64", "Windows (`x64`)"),
    ("windowsarm64", "Windows (`arm64`)"),
    ("linux64", "Linux (`x64`)"),
]


def download_url(repo: str, tag: str, filename: str) -> str:
    """构造 GitHub Release 资产下载直链。"""
    clean_repo = repo.strip().strip("/")
    clean_tag = tag.strip().strip("/")
    quoted = urllib.parse.quote(filename.strip())
    return f"https://github.com/{clean_repo}/releases/download/{clean_tag}/{quoted}"


def read_sha256sums_text(assets_dir: pathlib.Path, explicit_path: pathlib.Path | None) -> str:
    """读取 SHA256SUMS.txt 文本。"""
    candidate = explicit_path or (assets_dir / "SHA256SUMS.txt")
    if candidate.is_file():
        return candidate.read_text(encoding="utf-8").strip()
    return ""


def _append_sha256sums_lines(
    lines: list[str],
    *,
    repo: str,
    tag: str,
    assets_dir: pathlib.Path,
    sha256sums_path: pathlib.Path | None,
) -> None:
    """将 SHA256SUMS.txt 下载链接与折叠正文追加到 Release 文本尾部。"""
    sha_text = read_sha256sums_text(assets_dir, sha256sums_path)
    if not sha_text:
        return
    sha_name = (sha256sums_path or (assets_dir / "SHA256SUMS.txt")).name
    lines.append(
        f"- **校验清单**：[`{sha_name}`]({download_url(repo, tag, sha_name)})"
    )
    lines.extend(
        [
            "",
            "<details>",
            "<summary>SHA256SUMS.txt</summary>",
            "",
            "```text",
            sha_text,
            "```",
            "",
            "</details>",
        ]
    )


def _collect_browser_runtime_section(
    *,
    repo: str,
    tag: str,
    assets_dir: pathlib.Path,
    manifest_path: pathlib.Path,
    heading: str,
) -> list[str]:
    """构建 5 平台 CEF 浏览器运行时扩展下载矩阵并强校验归档齐备。"""
    if not manifest_path.is_file():
        raise RuntimeError(f"缺少浏览器扩展清单: {manifest_path}")

    doc = json.loads(manifest_path.read_text(encoding="utf-8"))
    platforms = doc.get("platforms")
    if not isinstance(platforms, dict):
        raise RuntimeError(f"browser-runtime-manifest.json 缺少 platforms: {manifest_path}")

    present_files = {p.name for p in assets_dir.iterdir() if p.is_file()}
    missing: list[str] = []
    rows: list[str] = [
        "| 平台 (Platform) | 扩展归档 (Archive) | 校验 (SHA-256) | 体积 (Size) |",
        "| --- | --- | --- | --- |",
    ]

    for slug, label in BROWSER_PLATFORM_SPECS:
        entry = platforms.get(slug)
        if not isinstance(entry, dict) or not entry.get("filename"):
            missing.append(f"platform:{slug}")
            continue
        filename = entry["filename"]
        if filename not in present_files:
            missing.append(filename)
        size_mib = float(entry.get("sizeBytes") or 0) / (1024 * 1024)
        sha_short = str(entry.get("sha256") or "")[:12]
        rows.append(
            f"| {label} | [📦 `{filename}`]({download_url(repo, tag, filename)}) | "
            f"`{sha_short}…` | {size_mib:.1f} MiB |"
        )

    if missing:
        raise RuntimeError(
            "runtime-assets 缺少以下预期浏览器扩展包，拒绝生成残缺 Release: "
            + ", ".join(missing)
        )

    return [
        heading,
        "",
        *rows,
        "",
        "- 桌面端内置下载自动走 `gh-proxy.com` / `ghfast.top` / 自定义镜像断点续传 + SHA-256 强制校验。",
        "- 亦支持在 **扩展中心** 或 **浏览器面板** 离线导入上述对应平台的 `.tar.xz` 安装包。",
        f"- **扩展清单**：[`{manifest_path.name}`]({download_url(repo, tag, manifest_path.name)})",
    ]


def render_desktop_notes(
    *,
    repo: str,
    tag: str,
    assets_dir: pathlib.Path,
    latest_json_path: pathlib.Path,
    sha256sums_path: pathlib.Path | None,
    browser_assets_dir: pathlib.Path | None = None,
    browser_manifest_path: pathlib.Path | None = None,
) -> str:
    """基于 `latest.json`（及可选同步浏览器扩展）生成桌面客户端五平台下载矩阵，缺包 fail-closed。"""
    if not latest_json_path.is_file():
        raise RuntimeError(f"缺少桌面更新清单: {latest_json_path}")

    doc = json.loads(latest_json_path.read_text(encoding="utf-8"))
    platforms = doc.get("platforms")
    if not isinstance(platforms, dict):
        raise RuntimeError(f"latest.json 缺少 platforms 字段: {latest_json_path}")

    present_files = {p.name for p in assets_dir.iterdir() if p.is_file()}
    missing: list[str] = []
    rows: list[str] = [
        "| 平台 / 架构 (Platform) | 推荐安装包 (Recommended) | 备选格式 (Alternative) | 校验 (SHA-256) |",
        "| --- | --- | --- | --- |",
    ]

    for key, label, primary_fmt, alt_fmts in DESKTOP_PLATFORM_SPECS:
        entry = platforms.get(key)
        if not isinstance(entry, dict):
            missing.append(f"platform:{key}")
            continue
        pkgs = entry.get("packages") or {}
        primary_pkg = pkgs.get(primary_fmt)
        if not isinstance(primary_pkg, dict) or not primary_pkg.get("filename"):
            missing.append(f"{key}:{primary_fmt}")
            continue
        primary_name = primary_pkg["filename"]
        if primary_name not in present_files:
            missing.append(primary_name)
        primary_cell = f"[📦 `{primary_name}`]({download_url(repo, tag, primary_name)})"

        alt_links: list[str] = []
        for fmt in alt_fmts:
            alt_pkg = pkgs.get(fmt)
            if isinstance(alt_pkg, dict) and alt_pkg.get("filename"):
                alt_name = alt_pkg["filename"]
                if alt_name not in present_files:
                    missing.append(alt_name)
                alt_links.append(f"[`{alt_name}`]({download_url(repo, tag, alt_name)})")
        alt_cell = " · ".join(alt_links) if alt_links else "—"
        sha_short = str(primary_pkg.get("sha256") or entry.get("sha256") or "")[:12]
        sha_cell = f"`{sha_short}…`" if sha_short else "—"
        rows.append(f"| {label} | {primary_cell} | {alt_cell} | {sha_cell} |")

    if missing:
        raise RuntimeError(
            "release-assets 缺少以下预期桌面端安装包，拒绝生成残缺 Release: "
            + ", ".join(missing)
        )

    lines: list[str] = [
        "## 安装包下载指引 / Downloads",
        "",
        *rows,
        "",
        f"- **自动更新清单**：[`latest.json`]({download_url(repo, tag, latest_json_path.name)})",
    ]

    b_dir = browser_assets_dir or (
        assets_dir if browser_manifest_path is not None else None
    )
    if b_dir is not None:
        b_manifest = browser_manifest_path or (b_dir / "browser-runtime-manifest.json")
        lines.append("")
        lines.extend(
            _collect_browser_runtime_section(
                repo=repo,
                tag=tag,
                assets_dir=b_dir,
                manifest_path=b_manifest,
                heading="## 嵌入式浏览器运行时扩展 / Browser Runtime (`zhuye-browser-host` + CEF OSR)",
            )
        )

    _append_sha256sums_lines(
        lines,
        repo=repo,
        tag=tag,
        assets_dir=assets_dir,
        sha256sums_path=sha256sums_path,
    )
    lines.append("")
    return "\n".join(lines)


def render_browser_runtime_notes(
    *,
    repo: str,
    tag: str,
    assets_dir: pathlib.Path,
    manifest_path: pathlib.Path,
    sha256sums_path: pathlib.Path | None,
) -> str:
    """基于 `browser-runtime-manifest.json` 生成五平台浏览器扩展下载矩阵，缺包 fail-closed。"""
    lines = _collect_browser_runtime_section(
        repo=repo,
        tag=tag,
        assets_dir=assets_dir,
        manifest_path=manifest_path,
        heading="## 烛夜内置浏览器运行时扩展 (`zhuye-browser-host` + CEF OSR)",
    )
    _append_sha256sums_lines(
        lines,
        repo=repo,
        tag=tag,
        assets_dir=assets_dir,
        sha256sums_path=sha256sums_path,
    )
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--mode",
        choices=("desktop", "browser-runtime"),
        required=True,
        help="生成桌面主包 (desktop) 或浏览器扩展侧车 (browser-runtime) Release 正文",
    )
    parser.add_argument("--tag", required=True, help="GitHub Release tag 名")
    parser.add_argument(
        "--repo",
        default="Asketisch/ZhuYe-Desktop",
        help="GitHub owner/repo（默认 Asketisch/ZhuYe-Desktop）",
    )
    parser.add_argument("--assets-dir", required=True, type=pathlib.Path)
    parser.add_argument("--latest-json", type=pathlib.Path, default=None)
    parser.add_argument("--manifest", type=pathlib.Path, default=None)
    parser.add_argument("--browser-assets-dir", type=pathlib.Path, default=None)
    parser.add_argument("--browser-manifest", type=pathlib.Path, default=None)
    parser.add_argument("--sha256sums", type=pathlib.Path, default=None)
    parser.add_argument("--out", required=True, type=pathlib.Path)
    args = parser.parse_args()

    try:
        if args.mode == "desktop":
            latest_path = args.latest_json or (args.assets_dir / "latest.json")
            body = render_desktop_notes(
                repo=args.repo,
                tag=args.tag,
                assets_dir=args.assets_dir,
                latest_json_path=latest_path,
                sha256sums_path=args.sha256sums,
                browser_assets_dir=args.browser_assets_dir,
                browser_manifest_path=args.browser_manifest,
            )
        else:
            manifest_path = args.manifest or (
                args.assets_dir / "browser-runtime-manifest.json"
            )
            body = render_browser_runtime_notes(
                repo=args.repo,
                tag=args.tag,
                assets_dir=args.assets_dir,
                manifest_path=manifest_path,
                sha256sums_path=args.sha256sums,
            )
    except Exception as exc:
        print(f"✗ {exc}", file=sys.stderr)
        return 1

    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(body, encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
