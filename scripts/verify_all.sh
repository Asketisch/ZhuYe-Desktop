#!/usr/bin/env bash
# scripts/verify_all.sh —— ZhuYe-Desktop 多系统本地全链路顺序预检脚本。
#
# 按「从快到慢、先静态后编译再跨平台与打包」的顺序逐阶段门禁执行（任一阶段失败即停并给出续跑命令），
# 覆盖除触发 GitHub Actions、远端 Release 下载与真模型 API 调用之外的全部本地测试与校验。
#
# 用法:
#   ./scripts/verify_all.sh                        # 完整全量顺序测试（阶段 1-6, 8-9；arm64 需 --with-linux-arm64）
#   ./scripts/verify_all.sh --ci-only              # 对齐 docs-gate + ci.yml + Windows xwin（跳过重打包与阶段 8）
#   ./scripts/verify_all.sh --fast-pkg             # 打包阶段改用 --fast（release-fast，速度约 2 倍）
#   ./scripts/verify_all.sh --release-docker-pkg   # Docker Linux 打包强制使用 --release（lto = thin）
#   ./scripts/verify_all.sh --with-macos-x86-pkg   # macOS arm64 宿主上强制执行 x86_64-apple-darwin 交叉打包
#   ./scripts/verify_all.sh --with-linux-arm64     # 额外执行阶段 7（Docker Linux arm64 全量 + 打包）
#   ./scripts/verify_all.sh --skip-window-e2e      # 在 host-e2e 中跳过 L5 原生窗口弹窗冒烟（无图形会话时适用）
#   ./scripts/verify_all.sh --fetch-audit          # 允许 cargo audit 联网更新 RustSec 漏洞库（默认离线 --no-fetch）
#   ./scripts/verify_all.sh --from <stage>         # 从指定编号或阶段名断点续跑（如 --from 5 或 --from linux-x64）
#   ./scripts/verify_all.sh --only <s1,s2,...>     # 仅顺序执行指定阶段（逗号分隔编号或阶段名）
#   ./scripts/verify_all.sh --skip <s1,s2,...>     # 跳过指定阶段（逗号分隔编号或阶段名）
#   ./scripts/verify_all.sh --clean-after          # Docker 阶段结束后自动修剪容器构建缓存
#   ./scripts/verify_all.sh --keep-going           # 某阶段失败后仍继续执行后续阶段（最终非零退出，绝不假绿）
#   ./scripts/verify_all.sh --list                 # 列出全部阶段定义与对应 GitHub Actions 工作流
#   ./scripts/verify_all.sh --dry-run              # 预览将执行的阶段与命令，不实际执行
#   -h, --help                                     # 显示帮助

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

FROM_STAGE=""
HAS_FROM=false
ONLY_STAGES=""
HAS_ONLY=false
SKIP_STAGES=""
HAS_SKIP=false
CI_ONLY=false
CI_PKG=false
FAST_PKG=false
RELEASE_DOCKER_PKG=false
WITH_MACOS_X86_PKG=false
WITH_LINUX_ARM64=false
SKIP_WINDOW_E2E=false
FETCH_AUDIT=false
CLEAN_AFTER=false
KEEP_GOING=false
LIST_ONLY=false
DRY_RUN=false

STAGE_IDS=(
    "static"
    "host-rust"
    "host-e2e"
    "macos-pkg"
    "linux-x64"
    "windows-xwin"
    "linux-arm64"
    "perf-release-dry"
    "artifacts-verify"
)

die() { echo "FAIL: $*" >&2; exit 2; }

usage() {
    sed -n '2,23p' "$0" | sed 's/^# \{0,1\}//'
    exit "${1:-0}"
}

stage_desc() {
    case "$1" in
        static)           echo "L1 静态审查 + 图标校验 + 调度器自测 + YAML + cargo fmt + 离线 audit" ;;
        host-rust)        echo "宿主 Rust 跨 workspace 解析、Clippy、L2+L3 全量单测、doctest 与交叉检查" ;;
        host-e2e)         echo "宿主无头离线网关全链路与 L5 原生 GPUI 真窗口冒烟" ;;
        macos-pkg)        echo "macOS 原生/交叉打包 (.app/.dmg + CEF OSR)、L4 产物审计与冷启动" ;;
        linux-x64)        echo "Docker Linux x64 全量门禁 (L1-L5 + 网关 + audit + deb/AppImage 打包与性能)" ;;
        windows-xwin)     echo "Docker Windows MSVC (x64 + ARM64) 跨平台全目标检查与 Windows 静态守卫" ;;
        linux-arm64)      echo "Docker Linux ARM64 全量门禁与打包审计 (可选 --with-linux-arm64)" ;;
        perf-release-dry) echo "release-fast 全量性能基线 + 发布清单/Release 说明干跑与构建预览" ;;
        artifacts-verify) echo "本地打包产物 SHA256 校验、子模块洁净与工作区零污染守卫" ;;
        *)                return 1 ;;
    esac
}

stage_ci_map() {
    case "$1" in
        static)           echo "docs-gate.yml + ci.yml(runner-tests, fmt) + audit.yml(离线)" ;;
        host-rust)        echo "ci.yml(rust-macos / rust-linux) + release.yml(gate: frontend, backend)" ;;
        host-e2e)         echo "ci.yml(e2e-gateway, rust-macos e2e) + release.yml(gate: e2e, e2e-gateway)" ;;
        macos-pkg)        echo "ci.yml(package-and-perf-macos) + release.yml(build: macos-arm64/x86_64)" ;;
        linux-x64)        echo "ci.yml(ubuntu, package-and-perf-ubuntu) + release.yml(gate, build: linux) + audit.yml" ;;
        windows-xwin)     echo "ci.yml(rust-cross-os: windows-*) + release.yml(windows 编译检查)" ;;
        linux-arm64)      echo "release.yml(linux-arm64 扩展验证)" ;;
        perf-release-dry) echo "ci.yml(schedule perf) + release.yml(release dry-run 清单矩阵)" ;;
        artifacts-verify) echo "release.yml(SHA256SUMS) + 工作区/子模块洁净守卫" ;;
        *)                return 1 ;;
    esac
}

resolve_stage_index() {
    local raw="$1" i norm
    norm="$(printf '%s' "$raw" | tr '[:upper:]' '[:lower:]')"
    if printf '%s' "$norm" | grep -Eq '^[0-9]+$'; then
        if [ "$norm" -ge 1 ] && [ "$norm" -le "${#STAGE_IDS[@]}" ]; then
            echo $((norm - 1))
            return 0
        fi
        return 1
    fi
    for i in "${!STAGE_IDS[@]}"; do
        if [ "${STAGE_IDS[$i]}" = "$norm" ]; then
            echo "$i"
            return 0
        fi
    done
    return 1
}

print_stage_list() {
    local i id num
    echo "可用顺序测试阶段（共 ${#STAGE_IDS[@]} 个）:"
    for i in "${!STAGE_IDS[@]}"; do
        id="${STAGE_IDS[$i]}"
        num=$((i + 1))
        printf "  [%d] %-17s %s\n" "$num" "$id" "$(stage_desc "$id")"
        printf "      └ 对应 Actions: %s\n" "$(stage_ci_map "$id")"
    done
}

while [ $# -gt 0 ]; do
    case "$1" in
        --from)
            [ $# -ge 2 ] || die "--from 需要阶段编号或名称"
            HAS_FROM=true; FROM_STAGE="$2"; shift 2 ;;
        --from=*)
            HAS_FROM=true; FROM_STAGE="${1#--from=}"; shift ;;
        --only)
            [ $# -ge 2 ] || die "--only 需要逗号分隔阶段列表"
            HAS_ONLY=true; ONLY_STAGES="$2"; shift 2 ;;
        --only=*)
            HAS_ONLY=true; ONLY_STAGES="${1#--only=}"; shift ;;
        --skip)
            [ $# -ge 2 ] || die "--skip 需要逗号分隔阶段列表"
            HAS_SKIP=true; SKIP_STAGES="$2"; shift 2 ;;
        --skip=*)
            HAS_SKIP=true; SKIP_STAGES="${1#--skip=}"; shift ;;
        --ci-only)            CI_ONLY=true; shift ;;
        --ci-pkg)             CI_PKG=true; shift ;;
        --fast-pkg)           FAST_PKG=true; shift ;;
        --release-docker-pkg) RELEASE_DOCKER_PKG=true; shift ;;
        --with-macos-x86-pkg) WITH_MACOS_X86_PKG=true; shift ;;
        --with-linux-arm64)   WITH_LINUX_ARM64=true; shift ;;
        --skip-window-e2e)    SKIP_WINDOW_E2E=true; shift ;;
        --fetch-audit)        FETCH_AUDIT=true; shift ;;
        --clean-after)        CLEAN_AFTER=true; shift ;;
        --keep-going)         KEEP_GOING=true; shift ;;
        --list)               LIST_ONLY=true; shift ;;
        --dry-run)            DRY_RUN=true; shift ;;
        -h|--help)            usage 0 ;;
        *)                    die "未知参数: $1（运行 --help 查看用法）" ;;
    esac
done

if $LIST_ONLY; then
    print_stage_list
    exit 0
fi

if $HAS_FROM && $HAS_ONLY; then
    die "--from 与 --only 不能同时使用"
fi

FROM_INDEX=0
if $HAS_FROM; then
    [ -n "$FROM_STAGE" ] || die "--from 不能为空"
    FROM_INDEX="$(resolve_stage_index "$FROM_STAGE")" \
        || die "未知 --from 阶段: ${FROM_STAGE}（运行 --list 查看可用阶段）"
fi

# 用逗号包裹的索引集合（兼容 macOS Bash 3.2，不使用关联数组）。
ONLY_CSV=""
EXPLICIT_ARM64=false
if $HAS_ONLY; then
    [ -n "$ONLY_STAGES" ] || die "--only 不能为空"
    IFS=',' read -r -a _only_tokens <<< "$ONLY_STAGES"
    [ "${#_only_tokens[@]}" -gt 0 ] || die "--only 不能为空"
    for tok in "${_only_tokens[@]}"; do
        [ -n "$tok" ] || die "--only 包含空阶段名: ${ONLY_STAGES}"
        idx="$(resolve_stage_index "$tok")" \
            || die "未知 --only 阶段: ${tok}（运行 --list 查看可用阶段）"
        ONLY_CSV="${ONLY_CSV},${idx},"
        if [ "${STAGE_IDS[$idx]}" = "linux-arm64" ]; then
            EXPLICIT_ARM64=true
        fi
    done
fi

SKIP_CSV=""
if $HAS_SKIP; then
    [ -n "$SKIP_STAGES" ] || die "--skip 不能为空"
    IFS=',' read -r -a _skip_tokens <<< "$SKIP_STAGES"
    [ "${#_skip_tokens[@]}" -gt 0 ] || die "--skip 不能为空"
    for tok in "${_skip_tokens[@]}"; do
        [ -n "$tok" ] || die "--skip 包含空阶段名: ${SKIP_STAGES}"
        idx="$(resolve_stage_index "$tok")" \
            || die "未知 --skip 阶段: ${tok}（运行 --list 查看可用阶段）"
        SKIP_CSV="${SKIP_CSV},${idx},"
    done
fi

in_csv() {
    local csv="$1" val="$2"
    case "$csv" in
        *,"${val}",*) return 0 ;;
        *) return 1 ;;
    esac
}

run_step() {
    local title="$1"
    shift
    echo "  ▶ ${title}"
    printf '    $'
    printf ' %q' "$@"
    echo ""
    if $DRY_RUN; then
        return 0
    fi
    "$@"
}

check_yaml_syntax() {
    if command -v actionlint >/dev/null 2>&1; then
        actionlint
        return 0
    fi
    python3 - <<'PY'
from pathlib import Path
import sys

try:
    import yaml  # type: ignore
except ImportError:
    print("提示: 未安装 actionlint 与 PyYAML，跳过 workflow YAML 语法解析（建议 brew install actionlint）")
    sys.exit(0)

files = sorted(Path(".github/workflows").glob("*.yml"))
files += sorted(Path(".github/actions").glob("*/action.yml"))
for wf in files:
    yaml.safe_load(wf.read_text(encoding="utf-8"))
print(f"YAML 语法解析通过（共 {len(files)} 个文件；提示: 可装 actionlint 进一步检查表达式语义）")
PY
}

run_select_reliability_smoke() {
    # 本地预检必须打印选择器输出，不能再丢弃。
    echo "    可靠性选择器冒烟（stores/reducer.rs）："
    printf 'crates/gpui/src/stores/reducer.rs\n' \
        | python3 "$ROOT/tests/verification/select_reliability.py" --from-file -
    local base="${ZHUYE_RELIABILITY_BASE:-origin/main}"
    if git rev-parse --verify "$base" >/dev/null 2>&1; then
        echo "    可靠性选择器（相对 ${base} 的变更）："
        python3 "$ROOT/tests/verification/select_reliability.py" --base "$base"
    else
        echo "    未找到基线 ${base}，跳过相对基线的选择器输出"
    fi
}

run_cargo_audit() {
    if ! command -v cargo-audit >/dev/null 2>&1; then
        echo "  提示: 宿主机未安装 cargo-audit，依赖漏洞扫描交由阶段 5 (Docker Linux) 执行"
        return 0
    fi
    local audit_json rc=0
    audit_json="$(mktemp "${TMPDIR:-/tmp}/zhuye-audit.XXXXXX.json")"
    local audit_args=(audit --format json --deny warnings)
    if ! $FETCH_AUDIT; then
        if [ ! -d "${CARGO_HOME:-$HOME/.cargo}/advisory-db/.git" ]; then
            rm -f "$audit_json"
            echo "  提示: 本地缺少 advisory-db 且未传 --fetch-audit，离线扫描交由阶段 5 (Docker Linux) 或传 --fetch-audit"
            return 0
        fi
        audit_args=(audit --no-fetch --stale --format json --deny warnings)
    fi
    set +e
    cargo "${audit_args[@]}" > "$audit_json"
    rc=$?
    set -e
    python3 - "$audit_json" "$rc" <<'PY'
import json
import sys

report_path, rc = sys.argv[1], int(sys.argv[2])
try:
    data = json.loads(open(report_path, encoding="utf-8").read())
except Exception as exc:
    raise SystemExit(f"cargo-audit JSON 解析失败 (rc={rc}): {exc}")

vulns = (data.get("vulnerabilities") or {}).get("list") or []
warnings = data.get("warnings") or {}
warn_summary = {k: len(v) for k, v in warnings.items() if v}
if vulns:
    for entry in vulns:
        adv = entry.get("advisory") or {}
        pkg = entry.get("package") or {}
        print(f"FAIL: 发现漏洞 {pkg.get('name')}@{pkg.get('version')} {adv.get('id')}: {adv.get('title')}", file=sys.stderr)
    raise SystemExit(1)
print(f"cargo-audit 零漏洞通过 (非漏洞告警: {warn_summary or '无'})")
PY
    rm -f "$audit_json"
}

host_cef_cache_dir() {
    local arch_key="${1:-}" os_name
    os_name="$(uname -s)"
    if [ -n "${ZHUYE_CEF_DIR:-}" ]; then
        printf '%s' "$ZHUYE_CEF_DIR"
        return 0
    fi
    if [ -n "${CEF_PATH:-}" ]; then
        printf '%s' "$CEF_PATH"
        return 0
    fi
    case "$os_name" in
        Darwin)
            [ -n "$arch_key" ] || {
                case "$(uname -m)" in
                    arm64|aarch64) arch_key="arm64" ;;
                    *) arch_key="x86_64" ;;
                esac
            }
            printf '%s/Library/Caches/zhuye-cef/macos-%s' "$HOME" "$arch_key"
            ;;
        Linux)
            [ -n "$arch_key" ] || {
                case "$(uname -m)" in
                    arm64|aarch64) arch_key="arm64" ;;
                    *) arch_key="x86_64" ;;
                esac
            }
            printf '%s/zhuye-cef/linux-%s' "${XDG_CACHE_HOME:-$HOME/.cache}" "$arch_key"
            ;;
        *)
            return 1
            ;;
    esac
}

cef_cache_has_sdk() {
    local base="$1" os_name
    os_name="$(uname -s)"
    [ -d "$base" ] || return 1
    case "$os_name" in
        Darwin)
            find "$base" -maxdepth 4 -type d -name "Chromium Embedded Framework.framework" 2>/dev/null | grep -q .
            ;;
        Linux)
            find "$base" -maxdepth 4 -type f -name "libcef.so" 2>/dev/null | grep -q .
            ;;
        *)
            return 1
            ;;
    esac
}

run_stage_script() {
    local bundle_dir="$1" bundle_types="$2" tmp_stage
    tmp_stage="$(mktemp -d "${TMPDIR:-/tmp}/zhuye-stage-check.XXXXXX")"
    if bash "$ROOT/tests/artifact/stage.sh" "$bundle_dir" "$bundle_types" "$tmp_stage"; then
        rm -rf "$tmp_stage"
        return 0
    fi
    rm -rf "$tmp_stage"
    return 1
}

verify_release_matrix_dry() {
    python3 - "$ROOT" <<'PY'
from pathlib import Path
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile

root = Path(sys.argv[1])
ver_line = ""
in_pkg = False
for line in (root / "Cargo.toml").read_text(encoding="utf-8").splitlines():
    s = line.strip()
    if s == "[workspace.package]":
        in_pkg = True
        continue
    if s.startswith("["):
        in_pkg = False
    if in_pkg and s.startswith("version"):
        ver_line = s.split('"')[1]
        break
assert ver_line, "无法读取 Cargo.toml [workspace.package].version"

real_files: list[Path] = []
for rel in (
    "target/release/bundle",
    "target/release-fast/bundle",
    "target/x86_64-apple-darwin/release/bundle",
    "target/x86_64-apple-darwin/release-fast/bundle",
    "target/aarch64-unknown-linux-gnu/release/bundle",
    "target/aarch64-unknown-linux-gnu/release-fast/bundle",
):
    bdir = root / rel
    if not bdir.is_dir():
        continue
    for pat in (
        f"dmg/ZhuYe_{ver_line}_*.dmg",
        f"deb/zhuye-desktop_{ver_line}_*.deb",
        f"appimage/ZhuYe_{ver_line}_*.AppImage",
    ):
        real_files.extend(sorted(bdir.glob(pat)))

with tempfile.TemporaryDirectory(prefix="zhuye-release-dry-") as tmp:
    assets = Path(tmp) / "release-assets"
    assets.mkdir()
    real_names: set[str] = set()
    for src in real_files:
        dst = assets / src.name
        if not dst.exists():
            os.symlink(src, dst)
            real_names.add(src.name)

    expected = [
        f"ZhuYe_{ver_line}_arm64.dmg",
        f"ZhuYe_{ver_line}_x86_64.dmg",
        f"zhuye-desktop_{ver_line}_amd64.deb",
        f"ZhuYe_{ver_line}_x86_64.AppImage",
        f"zhuye-desktop_{ver_line}_arm64.deb",
        f"ZhuYe_{ver_line}_aarch64.AppImage",
        f"ZhuYe_{ver_line}_x64-setup.exe",
        f"ZhuYe_{ver_line}_x64_en-US.msi",
        f"ZhuYe_{ver_line}_arm64-setup.exe",
        f"ZhuYe_{ver_line}_arm64_en-US.msi",
    ]
    stubbed: list[str] = []
    for name in expected:
        dst = assets / name
        if not dst.exists():
            dst.write_text(f"dry-run-stub-{name}\n", encoding="utf-8")
            stubbed.append(name)

    sums_lines = []
    for p in sorted(assets.iterdir()):
        h = hashlib.sha256()
        with p.open("rb") as fh:
            for chunk in iter(lambda: fh.read(1024 * 1024), b""):
                h.update(chunk)
        sums_lines.append(f"{h.hexdigest()}  {p.name}")
    (assets / "SHA256SUMS.txt").write_text("\n".join(sums_lines) + "\n", encoding="utf-8")

    subprocess.run(
        [
            "bash",
            str(root / "scripts/gen-latest-json.sh"),
            "--require-formats=dmg,deb,appimage,setup,msi",
            str(assets),
            ver_line,
            "Asketisch/ZhuYe-Desktop",
            str(assets / "latest.json"),
        ],
        check=True,
    )
    out_md = Path(tmp) / "desktop-release-body.md"
    subprocess.run(
        [
            "python3",
            str(root / "scripts/gen-desktop-release-notes.py"),
            "--mode",
            "desktop",
            "--tag",
            f"v{ver_line}",
            "--repo",
            "Asketisch/ZhuYe-Desktop",
            "--assets-dir",
            str(assets),
            "--out",
            str(out_md),
        ],
        check=True,
    )
    body = out_md.read_text(encoding="utf-8")
    assert "SHA256SUMS.txt" in body, "Release 正文缺少 SHA256SUMS.txt"
    print(
        f"Release 矩阵干跑通过 (v{ver_line}): 实产 {len(real_names)} 项 {sorted(real_names)} | 跨平台占位 {len(stubbed)} 项"
    )
PY
}

verify_dist_artifacts() {
    local found=0 sum_file f dir
    if [ -d "$ROOT/dist" ]; then
        for sum_file in "$ROOT/dist"/*.sha256; do
            [ -e "$sum_file" ] || continue
            found=1
            (
                cd "$ROOT/dist"
                if command -v sha256sum >/dev/null 2>&1; then
                    sha256sum -c "$(basename "$sum_file")"
                else
                    shasum -a 256 -c "$(basename "$sum_file")"
                fi
            )
        done
    fi
    for dir in \
        "$ROOT/target/release/bundle" \
        "$ROOT/target/release-fast/bundle" \
        "$ROOT/target/x86_64-apple-darwin/release/bundle" \
        "$ROOT/target/x86_64-apple-darwin/release-fast/bundle" \
        "$ROOT/target/aarch64-unknown-linux-gnu/release/bundle" \
        "$ROOT/target/aarch64-unknown-linux-gnu/release-fast/bundle"; do
        [ -d "$dir" ] || continue
        while IFS= read -r f; do
            [ -s "$f" ] || { echo "FAIL: 发现空打包产物: $f" >&2; return 1; }
            found=1
            if command -v sha256sum >/dev/null 2>&1; then
                sha256sum "$f"
            else
                shasum -a 256 "$f"
            fi
        done < <(find "$dir" -maxdepth 2 -type f \( -name '*.dmg' -o -name '*.deb' -o -name '*.AppImage' -o -name '*.msi' -o -name '*.exe' \) 2>/dev/null | sort)
    done
    if [ "$found" -eq 0 ]; then
        echo "  提示: 本地暂无 dist/*.sha256 或 bundle 安装包（--ci-only 或未运行打包阶段）"
    fi
}

verify_clean_git_delta() {
    local after_status sub_after
    after_status="$(git -C "$ROOT" status --porcelain)"
    if [ "$after_status" != "$INITIAL_GIT_STATUS" ]; then
        echo "FAIL: 测试过程引入了预期之外的工作区变更:" >&2
        diff -u <(printf '%s\n' "$INITIAL_GIT_STATUS") <(printf '%s\n' "$after_status") || true
        return 1
    fi
    if [ -d "$ROOT/zhuye-agent/.git" ] || [ -f "$ROOT/zhuye-agent/.git" ]; then
        sub_after="$(git -C "$ROOT/zhuye-agent" status --porcelain)"
        if [ "$sub_after" != "$INITIAL_SUBMODULE_STATUS" ]; then
            echo "FAIL: 测试过程污染了 zhuye-agent submodule:" >&2
            diff -u <(printf '%s\n' "$INITIAL_SUBMODULE_STATUS") <(printf '%s\n' "$sub_after") || true
            return 1
        fi
    fi
    echo "工作区与 submodule 洁净度校验通过（与启动前 git status 一致）。"
}

stage_static() {
    run_step "L1 静态审查层 (GATE_STRICT=1 tests/run_all.sh static)" \
        env GATE_STRICT=1 bash "$ROOT/tests/run_all.sh" static
    run_step "图标双源图校验 (scripts/gen-icons.sh --check)" \
        bash "$ROOT/scripts/gen-icons.sh" --check
    run_step "Python 调度器、可靠性选择器、性能自测与发版/全链路守卫" \
        python3 -m unittest -v \
        tests.test_runner \
        tests.test_performance \
        tests.verification.test_select_reliability \
        tests.test_release_gate \
        tests.test_verify_scripts
    run_step "校验 runner.py 任务注册表完整性" \
        python3 "$ROOT/tests/runner.py" list
    run_step "校验 diff 可靠性选择器入口" \
        run_select_reliability_smoke
    run_step "macOS codesign 授权自测" \
        bash "$ROOT/tests/artifact/codesign-entitlements.test.sh"
    run_step "校验 GitHub Workflows 与 Actions YAML 语法" \
        check_yaml_syntax
    run_step "自有 6 crate rustfmt 检查" \
        cargo fmt -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui -- --check
    run_step "依赖安全漏洞扫描 (cargo-audit)" \
        run_cargo_audit
}

stage_host_rust() {
    run_step "宿主 L3 + L2 全量检查与测试 (backend + frontend, --locked)" \
        env GATE_STRICT=1 BACKEND_COVERAGE=0 BACKEND_SKIP_FMT=1 BACKEND_LOCKED=1 FRONTEND_SKIP_CHECK=1 \
        bash "$ROOT/tests/run_all.sh" backend frontend

    local cef_dir=""
    cef_dir="$(host_cef_cache_dir || true)"
    if $DRY_RUN; then
        echo "  ▶ 若本地存在 CEF 158 SDK 缓存则校验 browser-host --features cef-osr"
        echo "    $ CEF_PATH=<host-cef-cache> cargo check --locked -p browser-host --features cef-osr --all-targets"
    elif [ -n "$cef_dir" ] && cef_cache_has_sdk "$cef_dir"; then
        run_step "CEF OSR Sidecar 特性编译检查 (browser-host --features cef-osr)" \
            env CEF_PATH="$cef_dir" cargo check --locked -p browser-host --features cef-osr --all-targets
    else
        echo "  提示: 本地未缓存当前架构 CEF SDK (${cef_dir:-unknown})，跳过 host cef-osr check（由 macos-pkg / linux-x64 打包阶段覆盖）"
    fi

    if [ "$(uname -s)" = "Darwin" ] && [ "$(uname -m)" = "arm64" ]; then
        if $DRY_RUN || rustup target list --installed 2>/dev/null | grep -qx "x86_64-apple-darwin"; then
            run_step "macOS x86_64 全仓交叉检查 (x86_64-apple-darwin)" \
                cargo check --locked --target x86_64-apple-darwin \
                -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui \
                --features gpui/test-support --all-targets
        else
            echo "  提示: 未安装 x86_64-apple-darwin rustup target，跳过 x86_64 交叉检查"
        fi
    fi
}

stage_host_e2e() {
    run_step "构建调试二进制 (zhuye-desktop + desktop_ipc_bridge + zhuye-remote-host)" \
        cargo build --locked -p gpui --bin zhuye-desktop
    run_step "构建无头桥接器与远程扩展 Sidecar 测试二进制" \
        bash -c 'cargo build --locked -p desktop-host --example desktop_ipc_bridge && cargo build --locked -p remote-host --bin zhuye-remote-host'
    run_step "无头离线网关全链路 (e2e-gateway, 4 并发)" \
        env GATE_STRICT=1 ZHUYE_E2E_JOBS=4 ZHUYE_E2E_AUTO_BUILD=0 \
        ZHUYE_DESKTOP_IPC_BIN="$ROOT/target/debug/examples/desktop_ipc_bridge" \
        bash "$ROOT/tests/run_all.sh" e2e-gateway

    if $SKIP_WINDOW_E2E; then
        echo "  [SKIP] 已传 --skip-window-e2e，跳过 L5 原生 GPUI 真窗口冒烟"
    else
        run_step "L5 原生 GPUI 真窗口冒烟 (tests/run_all.sh e2e)" \
            env E2E_REQUIRED=1 GATE_STRICT=1 E2E_APP_BIN="$ROOT/target/debug/zhuye-desktop" \
            bash "$ROOT/tests/run_all.sh" e2e
    fi
}

stage_macos_pkg() {
    local pkg_profile="release"
    local build_args=(--locked --bundles=app,dmg)
    if $FAST_PKG || { $CI_ONLY && $CI_PKG; }; then
        pkg_profile="release-fast"
        build_args+=(--fast)
    fi
    if ! $DRY_RUN && [ -d "$ROOT/target/${pkg_profile}/bundle/dmg" ]; then
        local app_ver
        app_ver="$(awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version = /{print; exit}' "$ROOT/Cargo.toml" | cut -d'"' -f2)"
        find "$ROOT/target/${pkg_profile}/bundle/dmg" -maxdepth 1 -type f -name "*.dmg" ! -name "ZhuYe_${app_ver}_*.dmg" -delete 2>/dev/null || true
    fi

    run_step "macOS 原生打包 (${pkg_profile}: app,dmg + 内置 CEF OSR)" \
        bash "$ROOT/scripts/build.sh" "${build_args[@]}"
    run_step "macOS L4 发布产物深度审计 (codesign + Entitlements + DMG + CEF smoke)" \
        env ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=app,dmg GATE_STRICT=1 \
        DIST_DIR="$ROOT/target/${pkg_profile}/bundle" LIBGL_ALWAYS_SOFTWARE=1 \
        bash "$ROOT/tests/run_all.sh" artifact
    run_step "macOS 产物暂存清单校验 (tests/artifact/stage.sh)" \
        run_stage_script "$ROOT/target/${pkg_profile}/bundle" "app,dmg"
    run_step "macOS 打包二进制冷启动性能校验 (--cold-start-only)" \
        env ZHUYE_PERF_BIN="$ROOT/target/${pkg_profile}/zhuye-desktop" \
        python3 "$ROOT/tests/performance.py" --cold-start-only

    if [ "$(uname -m)" = "arm64" ] && rustup target list --installed 2>/dev/null | grep -qx "x86_64-apple-darwin"; then
        local x64_cef="${ZHUYE_CEF_DIR_X64:-$(host_cef_cache_dir x86_64)}"
        if $DRY_RUN || $WITH_MACOS_X86_PKG || cef_cache_has_sdk "$x64_cef"; then
            if ! $DRY_RUN && [ -d "$ROOT/target/x86_64-apple-darwin/${pkg_profile}/bundle/dmg" ]; then
                local app_ver
                app_ver="$(awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version = /{print; exit}' "$ROOT/Cargo.toml" | cut -d'"' -f2)"
                find "$ROOT/target/x86_64-apple-darwin/${pkg_profile}/bundle/dmg" -maxdepth 1 -type f -name "*.dmg" ! -name "ZhuYe_${app_ver}_*.dmg" -delete 2>/dev/null || true
            fi
            local x64_build_args=("${build_args[@]}" --target=x86_64-apple-darwin)
            run_step "macOS x86_64 交叉打包 (${pkg_profile}: app,dmg)" \
                bash "$ROOT/scripts/build.sh" "${x64_build_args[@]}"
            run_step "macOS x86_64 L4 发布产物审计" \
                env ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=app,dmg GATE_STRICT=1 \
                DIST_DIR="$ROOT/target/x86_64-apple-darwin/${pkg_profile}/bundle" LIBGL_ALWAYS_SOFTWARE=1 \
                bash "$ROOT/tests/run_all.sh" artifact
            run_step "macOS x86_64 产物暂存校验 (stage.sh)" \
                run_stage_script "$ROOT/target/x86_64-apple-darwin/${pkg_profile}/bundle" "app,dmg"
        else
            echo "  提示: 本地未缓存 macOS x86_64 CEF SDK (${x64_cef}) 且未传 --with-macos-x86-pkg，跳过 x86_64 .dmg 打包"
        fi
    fi
}

run_docker_linux_stage() {
    local arch="$1" title="$2"
    local args=("$ROOT/scripts/docker_ci.sh" check --arch "$arch" --mode full --targets linux)
    if ! $CI_ONLY || $CI_PKG; then
        args+=(--with-pkg)
        if $RELEASE_DOCKER_PKG && ! $FAST_PKG; then
            args+=(--pkg-profile release)
        else
            args+=(--pkg-profile fast)
        fi
    fi
    $FETCH_AUDIT && args+=(--fetch-audit)
    $CLEAN_AFTER && args+=(--clean-after)
    run_step "$title" "${args[@]}"
}

stage_linux_x64() {
    run_docker_linux_stage "amd64" "Docker Linux x64 全量门禁与打包审计"
}

stage_windows_xwin() {
    local args=("$ROOT/scripts/docker_ci.sh" check --arch amd64 --mode full --targets win-x64,win-arm64)
    $CLEAN_AFTER && args+=(--clean-after)
    run_step "Docker Windows MSVC (x64 + ARM64) 全目标交叉检查" "${args[@]}"
    run_step "Windows PE / 环境变量静态守卫与 SSH 验收脚本语法校验" \
        bash "$ROOT/tests/static/artifact-windows-pe.test.sh"
    run_step "Windows 窗口隔离环境自测" \
        bash "$ROOT/tests/static/e2e-windows-env.test.sh"
    run_step "Windows OpenSSH 验收脚本字节码校验" \
        python3 -m py_compile "$ROOT/tests/live/windows_ssh_acceptance.py"
    echo "  提示: Windows 运行期 cargo test、ssh-windows-e2e、e2e-native-windows 与 Inno Setup/WiX 打包需真实 Windows Runner，本地由 xwin check + 静态守卫覆盖。"
}

stage_linux_arm64() {
    run_docker_linux_stage "arm64" "Docker Linux ARM64 全量门禁与打包审计"
}

stage_perf_release_dry() {
    run_step "构建宿主 release-fast 二进制 (性能基线采样)" \
        cargo build --locked --profile release-fast -p gpui --bin zhuye-desktop
    run_step "执行全量性能预算门禁 (冷启动 + gpui perf_tests + desktop-host perf_budgets)" \
        env ZHUYE_PERF_BIN="$ROOT/target/release-fast/zhuye-desktop" \
        ZHUYE_PERF_CARGO_PROFILE=release-fast \
        python3 "$ROOT/tests/performance.py"
    run_step "打包脚本计划预览 (scripts/build.sh --dry-run)" \
        bash "$ROOT/scripts/build.sh" --dry-run
    run_step "跨平台 Release 清单 (latest.json / SHA256SUMS / Release 说明) 干跑验证" \
        verify_release_matrix_dry
}

stage_artifacts_verify() {
    if ! $CI_ONLY || $CI_PKG; then
        run_step "校验本地安装包与 SHA256 摘要" verify_dist_artifacts
    fi
    run_step "校验工作区与 zhuye-agent submodule 零污染" verify_clean_git_delta
}

stage_fn() {
    case "$1" in
        static)           echo "stage_static" ;;
        host-rust)        echo "stage_host_rust" ;;
        host-e2e)         echo "stage_host_e2e" ;;
        macos-pkg)        echo "stage_macos_pkg" ;;
        linux-x64)        echo "stage_linux_x64" ;;
        windows-xwin)     echo "stage_windows_xwin" ;;
        linux-arm64)      echo "stage_linux_arm64" ;;
        perf-release-dry) echo "stage_perf_release_dry" ;;
        artifacts-verify) echo "stage_artifacts_verify" ;;
        *)                return 1 ;;
    esac
}

should_skip_reason() {
    local idx="$1" id="$2"
    if [ "$idx" -lt "$FROM_INDEX" ]; then
        echo "--from=${STAGE_IDS[$FROM_INDEX]}"
        return 0
    fi
    if [ -n "$ONLY_CSV" ] && ! in_csv "$ONLY_CSV" "$idx"; then
        echo "不在 --only 列表"
        return 0
    fi
    if [ -n "$SKIP_CSV" ] && in_csv "$SKIP_CSV" "$idx"; then
        echo "命中 --skip"
        return 0
    fi
    if [ "$id" = "linux-arm64" ] && ! $WITH_LINUX_ARM64 && ! $EXPLICIT_ARM64; then
        echo "未传 --with-linux-arm64"
        return 0
    fi
    if $CI_ONLY && [ "$id" = "macos-pkg" ] && ! $CI_PKG; then
        echo "--ci-only"
        return 0
    fi
    if $CI_ONLY && [ "$id" = "perf-release-dry" ]; then
        echo "--ci-only"
        return 0
    fi
    if [ "$id" = "macos-pkg" ] && [ "$(uname -s)" != "Darwin" ]; then
        echo "非 macOS 宿主"
        return 0
    fi
    return 1
}

build_resume_cmd() {
    local target_stage="$1"
    local cmd="./scripts/verify_all.sh --from ${target_stage}"
    $CI_ONLY && cmd="${cmd} --ci-only"
    $CI_PKG && cmd="${cmd} --ci-pkg"
    $FAST_PKG && cmd="${cmd} --fast-pkg"
    $RELEASE_DOCKER_PKG && cmd="${cmd} --release-docker-pkg"
    $WITH_MACOS_X86_PKG && cmd="${cmd} --with-macos-x86-pkg"
    $WITH_LINUX_ARM64 && cmd="${cmd} --with-linux-arm64"
    $SKIP_WINDOW_E2E && cmd="${cmd} --skip-window-e2e"
    $FETCH_AUDIT && cmd="${cmd} --fetch-audit"
    $CLEAN_AFTER && cmd="${cmd} --clean-after"
    $KEEP_GOING && cmd="${cmd} --keep-going"
    [ -n "$SKIP_STAGES" ] && cmd="${cmd} --skip ${SKIP_STAGES}"
    printf '%s' "$cmd"
}

RESULT_STATUSES=()
RESULT_DURATIONS=()
RESULT_NOTES=()
RESULT_LOGS=()

LOG_DIR=""
INITIAL_GIT_STATUS=""
INITIAL_SUBMODULE_STATUS=""
if ! $DRY_RUN; then
    LOG_DIR="$ROOT/target/verify-all/$(date +%Y%m%d-%H%M%S)"
    INITIAL_GIT_STATUS="$(git -C "$ROOT" status --porcelain)"
    if [ -d "$ROOT/zhuye-agent/.git" ] || [ -f "$ROOT/zhuye-agent/.git" ]; then
        INITIAL_SUBMODULE_STATUS="$(git -C "$ROOT/zhuye-agent" status --porcelain)"
    fi
fi

print_summary() {
    local total_s="$1" i id num st dur note log_p
    echo ""
    echo "═══════════════════════════════════════════════════════════════"
    echo "  ZhuYe-Desktop 顺序全量测试汇总（总耗时: ${total_s}s）"
    echo "═══════════════════════════════════════════════════════════════"
    for i in "${!STAGE_IDS[@]}"; do
        id="${STAGE_IDS[$i]}"
        num=$((i + 1))
        st="${RESULT_STATUSES[$i]:-PENDING}"
        dur="${RESULT_DURATIONS[$i]:-0}"
        note="${RESULT_NOTES[$i]:-}"
        log_p="${RESULT_LOGS[$i]:-}"
        printf "  [%d] %-17s %-8s %4ss" "$num" "$id" "$st" "$dur"
        if [ -n "$note" ]; then
            printf "  (%s)" "$note"
        fi
        if [ -n "$log_p" ]; then
            printf "  [%s]" "${log_p#$ROOT/}"
        fi
        echo ""
    done
    echo "═══════════════════════════════════════════════════════════════"
}

TOTAL_START="$SECONDS"
FAILED_STAGE_NAMES=()
FIRST_FAIL_RC=0
FIRST_FAIL_ID=""
echo "═══════════════════════════════════════════════════════════════"
echo "  ZhuYe-Desktop 本地全链路顺序预检（除 GH Actions / 远端下载 / 真模型）"
echo "  模式: $(if $CI_ONLY; then echo "CI-Only"; elif $FAST_PKG; then echo "Full (Fast-Pkg)"; else echo "Full (含原生打包与性能预算)"; fi) | Dry-Run: ${DRY_RUN} | Linux-ARM64: ${WITH_LINUX_ARM64} | Keep-Going: ${KEEP_GOING}"
if ! $DRY_RUN; then
    echo "  日志目录: ${LOG_DIR#$ROOT/}"
fi
echo "═══════════════════════════════════════════════════════════════"

for i in "${!STAGE_IDS[@]}"; do
    id="${STAGE_IDS[$i]}"
    num=$((i + 1))
    RESULT_STATUSES[$i]="PENDING"
    RESULT_DURATIONS[$i]="0"
    RESULT_NOTES[$i]=""
    RESULT_LOGS[$i]=""

    if skip_reason="$(should_skip_reason "$i" "$id")"; then
        RESULT_STATUSES[$i]="SKIP"
        RESULT_NOTES[$i]="$skip_reason"
        echo ""
        echo "── [${num}/${#STAGE_IDS[@]}] ${id} · 跳过 (${skip_reason}) ──"
        continue
    fi

    echo ""
    echo "═══════════════════════════════════════════════════════════════"
    echo "  [${num}/${#STAGE_IDS[@]}] ${id}: $(stage_desc "$id")"
    echo "  映射 Actions: $(stage_ci_map "$id")"
    echo "═══════════════════════════════════════════════════════════════"

    fn="$(stage_fn "$id")"
    stage_start="$SECONDS"
    rc=0
    if ! $DRY_RUN; then
        mkdir -p "$LOG_DIR"
        log_file="$LOG_DIR/$(printf '%02d' "$num")_${id}.log"
        RESULT_LOGS[$i]="$log_file"
        set +e
        (
            set -euo pipefail
            "$fn"
        ) 2>&1 | tee "$log_file"
        rc="${PIPESTATUS[0]}"
        set -e
    else
        set +e
        (
            set -euo pipefail
            "$fn"
        )
        rc=$?
        set -e
    fi
    RESULT_DURATIONS[$i]=$((SECONDS - stage_start))

    if [ "$rc" -eq 0 ]; then
        if $DRY_RUN; then
            RESULT_STATUSES[$i]="DRY-RUN"
        else
            RESULT_STATUSES[$i]="PASS"
        fi
    else
        RESULT_STATUSES[$i]="FAIL"
        RESULT_NOTES[$i]="exit=${rc}"
        FAILED_STAGE_NAMES+=("[${num}] ${id}")
        if [ "$FIRST_FAIL_RC" -eq 0 ]; then
            FIRST_FAIL_RC="$rc"
            FIRST_FAIL_ID="$id"
        fi
        resume_cmd="$(build_resume_cmd "$id")"
        if ! $KEEP_GOING; then
            print_summary $((SECONDS - TOTAL_START))
            echo "✗ 阶段 [${num}] ${id} 失败（退出码 ${rc}）。" >&2
            if [ -n "${RESULT_LOGS[$i]}" ]; then
                echo "  失败日志: ${RESULT_LOGS[$i]}" >&2
            fi
            echo "  修复后可从本阶段断点续跑:" >&2
            echo "    ${resume_cmd}" >&2
            exit "$rc"
        fi
        echo "⚠ 阶段 [${num}] ${id} 失败（退出码 ${rc}），按 --keep-going 继续执行后续阶段。" >&2
    fi
done

print_summary $((SECONDS - TOTAL_START))
if [ "${#FAILED_STAGE_NAMES[@]}" -gt 0 ]; then
    echo "✗ 共 ${#FAILED_STAGE_NAMES[@]} 个阶段失败: ${FAILED_STAGE_NAMES[*]}" >&2
    resume_cmd="$(build_resume_cmd "$FIRST_FAIL_ID")"
    echo "  可从首个失败阶段断点续跑:" >&2
    echo "    ${resume_cmd}" >&2
    exit "$FIRST_FAIL_RC"
fi
if $DRY_RUN; then
    echo "✅ Dry-run 预览完成（未执行实际测试）。"
else
    echo "✅ 全部已选阶段顺序测试通过。"
fi
