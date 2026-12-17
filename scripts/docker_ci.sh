#!/usr/bin/env bash
# scripts/docker_ci.sh —— ZhuYe-Desktop 本仓跨平台 Docker 编译与门禁入口（复用 zhuye-agent/docker 底座）。
#
# 用法:
#   ./scripts/docker_ci.sh build-image [--arch amd64|arm64|all]
#   ./scripts/docker_ci.sh up          [--arch amd64|arm64]
#   ./scripts/docker_ci.sh down        [--arch amd64|arm64|all]
#   ./scripts/docker_ci.sh shell       [--arch amd64|arm64]
#   ./scripts/docker_ci.sh exec        [--arch amd64|arm64] -- <命令...>
#   ./scripts/docker_ci.sh check       [--arch amd64|arm64] [--mode quick|full] [--targets linux,win-x64,win-arm64] [--with-pkg] [--pkg-profile fast|release] [--fetch-audit] [--clean-after]
#   ./scripts/docker_ci.sh pkg         [--arch amd64|arm64]
#   ./scripts/docker_ci.sh gc          [--arch amd64|arm64|all] [--deep] [--host]

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [ -f "$ROOT/zhuye-agent/docker/Dockerfile" ]; then
    DOCKER_CI_DIR="$ROOT/zhuye-agent/docker"
elif [ -f "$ROOT/../ZhuYe/docker/Dockerfile" ]; then
    DOCKER_CI_DIR="$ROOT/../ZhuYe/docker"
else
    echo "FAIL: 未找到共享 Docker 底座 $ROOT/zhuye-agent/docker（请先更新 zhuye-agent submodule）" >&2
    exit 1
fi

REPO_NAME="desktop"
DOCKER_CTX="${ZHUYE_DOCKER_CONTEXT:-kiri}"

die() { echo "FAIL: $*" >&2; exit 1; }

usage() {
    sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
    exit "${1:-0}"
}

expand_arches() {
    case "$1" in
        amd64|x86_64) echo "amd64" ;;
        arm64|aarch64) echo "arm64" ;;
        all) echo "amd64 arm64" ;;
        *) die "未知架构: $1（可选: amd64 / arm64 / all）" ;;
    esac
}

ensure_kiri_ready() {
    if [ "$DOCKER_CTX" = "kiri" ] && command -v kiri >/dev/null 2>&1; then
        if ! kiri engine status >/dev/null 2>&1; then
            echo "── 启动 Kiri 引擎 ──"
            kiri engine start
        fi
    fi
    docker --context "$DOCKER_CTX" info >/dev/null 2>&1 \
        || die "无法连接 Docker context=${DOCKER_CTX}（请检查 Kiri 是否已启动）"
}

ensure_shared_volumes() {
    local v
    for v in \
        zhuye_ci_cargo_registry \
        zhuye_ci_cargo_git \
        zhuye_ci_sccache_arm64 \
        zhuye_ci_sccache_amd64 \
        zhuye_ci_cef_arm64 \
        zhuye_ci_cef_amd64
    do
        docker --context "$DOCKER_CTX" volume inspect "$v" >/dev/null 2>&1 \
            || docker --context "$DOCKER_CTX" volume create "$v" >/dev/null
    done
}

RESOLVED_COMPOSE_KIND=""
RESOLVED_COMPOSE_BIN=""
RESOLVED_BUILDX_KIND=""
RESOLVED_BUILDX_BIN=""

resolve_realpath() {
    local target="$1" dir="" step=0
    while [ -L "$target" ] && [ "$step" -lt 16 ]; do
        dir="$(CDPATH="" cd -P "$(dirname "$target")" 2>/dev/null && pwd)" || return 1
        target="$(readlink "$target" 2>/dev/null)" || return 1
        case "$target" in
            /*) ;;
            *) target="${dir}/${target}" ;;
        esac
        step=$((step + 1))
    done
    [ -e "$target" ] || return 1
    dir="$(CDPATH="" cd -P "$(dirname "$target")" 2>/dev/null && pwd)" || return 1
    printf '%s/%s\n' "$dir" "$(basename "$target")"
}

iter_docker_plugin_candidates() {
    local plugin_name="$1"
    local docker_bin="" real_docker="" kiri_bin="" real_kiri="" kiri_root="" path_bin="" cand=""
    local candidates=()

    docker_bin="$(command -v docker 2>/dev/null || true)"
    if [ -n "$docker_bin" ]; then
        if real_docker="$(resolve_realpath "$docker_bin" 2>/dev/null)"; then
            candidates+=("$(dirname "$real_docker")/cli-plugins/${plugin_name}")
        fi
        candidates+=("$(dirname "$docker_bin")/cli-plugins/${plugin_name}")
    fi

    if [ "$DOCKER_CTX" = "kiri" ]; then
        kiri_bin="$(command -v kiri 2>/dev/null || true)"
        if [ -n "$kiri_bin" ] && real_kiri="$(resolve_realpath "$kiri_bin" 2>/dev/null)"; then
            if kiri_root="$(CDPATH="" cd -P "$(dirname "$real_kiri")/.." 2>/dev/null && pwd)"; then
                candidates+=("${kiri_root}/Resources/bin/cli-plugins/${plugin_name}")
            fi
        fi
    fi

    candidates+=("${HOME}/.docker/cli-plugins/${plugin_name}")

    path_bin="$(command -v "$plugin_name" 2>/dev/null || true)"
    if [ -n "$path_bin" ]; then
        candidates+=("$path_bin")
    fi

    candidates+=(
        "/usr/local/lib/docker/cli-plugins/${plugin_name}"
        "/usr/local/libexec/docker/cli-plugins/${plugin_name}"
        "/usr/lib/docker/cli-plugins/${plugin_name}"
        "/usr/libexec/docker/cli-plugins/${plugin_name}"
        "/opt/homebrew/lib/docker/cli-plugins/${plugin_name}"
        "/Applications/Kiri.app/Contents/Resources/bin/cli-plugins/${plugin_name}"
    )

    for cand in "${candidates[@]}"; do
        [ -n "$cand" ] && [ -x "$cand" ] && [ ! -d "$cand" ] || continue
        printf '%s\n' "$cand"
    done
}

resolve_compose_cmd() {
    [ -n "$RESOLVED_COMPOSE_KIND" ] && return 0
    if docker --context "$DOCKER_CTX" compose version </dev/null >/dev/null 2>&1; then
        RESOLVED_COMPOSE_KIND="plugin"
        return 0
    fi
    local cand=""
    while IFS= read -r cand; do
        [ -n "$cand" ] || continue
        if "$cand" --context "$DOCKER_CTX" version </dev/null >/dev/null 2>&1; then
            RESOLVED_COMPOSE_KIND="standalone"
            RESOLVED_COMPOSE_BIN="$cand"
            return 0
        fi
    done <<EOF
$(iter_docker_plugin_candidates "docker-compose")
EOF
    die "未找到可用的 docker compose 插件或 docker-compose（若使用 Kiri 请检查 Kiri.app/cli-plugins 或清理 ~/.docker/cli-plugins 失效软链）"
}

resolve_buildx_cmd() {
    [ -n "$RESOLVED_BUILDX_KIND" ] && return 0
    if docker --context "$DOCKER_CTX" buildx version </dev/null >/dev/null 2>&1; then
        RESOLVED_BUILDX_KIND="plugin"
        return 0
    fi
    local cand=""
    while IFS= read -r cand; do
        [ -n "$cand" ] || continue
        if "$cand" version </dev/null >/dev/null 2>&1; then
            RESOLVED_BUILDX_KIND="standalone"
            RESOLVED_BUILDX_BIN="$cand"
            return 0
        fi
    done <<EOF
$(iter_docker_plugin_candidates "docker-buildx")
EOF
    if [ "$DOCKER_CTX" = "kiri" ] && command -v kiri >/dev/null 2>&1; then
        if kiri buildx version </dev/null >/dev/null 2>&1; then
            RESOLVED_BUILDX_KIND="kiri"
            return 0
        fi
    fi
    die "未找到可用的 docker buildx 插件（若使用 Kiri 请检查 Kiri.app/cli-plugins 或清理 ~/.docker/cli-plugins 失效软链）"
}

compose_cmd() {
    local arch="$1"
    shift
    ensure_shared_volumes
    resolve_compose_cmd
    local results_dir="$ROOT/.test-results-docker-${arch}"
    mkdir -p "$results_dir"
    local compose_args=(
        -p "zhuye-ci-${REPO_NAME}-${arch}"
        -f "$DOCKER_CI_DIR/compose.yml"
        -f "$DOCKER_CI_DIR/compose.submodule.yml"
    )
    if [ "$RESOLVED_COMPOSE_KIND" = "plugin" ]; then
        ZHUYE_REPO_NAME="$REPO_NAME" \
        ZHUYE_REPO_DIR="$ROOT" \
        ZHUYE_RESULTS_DIR="$results_dir" \
        ZHUYE_ARCH="$arch" \
        docker --context "$DOCKER_CTX" compose "${compose_args[@]}" "$@"
    else
        # 当宿主 docker CLI 未配置 cliPluginsExtraDirs 或 ~/.docker/cli-plugins 存在失效软链时，
        # 回退到 Kiri 随附或独立的 docker-compose，避免被 docker 根命令误解析 -p 参数。
        ZHUYE_REPO_NAME="$REPO_NAME" \
        ZHUYE_REPO_DIR="$ROOT" \
        ZHUYE_RESULTS_DIR="$results_dir" \
        ZHUYE_ARCH="$arch" \
        DOCKER_CONTEXT="$DOCKER_CTX" \
        "$RESOLVED_COMPOSE_BIN" --context "$DOCKER_CTX" "${compose_args[@]}" "$@"
    fi
}

image_exists() {
    docker --context "$DOCKER_CTX" image inspect "zhuye-cross-ci:ubuntu24.04-${1}" >/dev/null 2>&1
}

build_image_for_arch() {
    local arch="$1"
    echo "── 构建镜像 zhuye-cross-ci:ubuntu24.04-${arch} (来源=${DOCKER_CI_DIR}, platform=linux/${arch}) ──"
    resolve_buildx_cmd
    local build_args=(
        build
        --load
        --platform "linux/${arch}"
        -t "zhuye-cross-ci:ubuntu24.04-${arch}"
        -f "$DOCKER_CI_DIR/Dockerfile"
        "$DOCKER_CI_DIR"
    )
    case "$RESOLVED_BUILDX_KIND" in
        plugin)
            docker --context "$DOCKER_CTX" buildx "${build_args[@]}"
            ;;
        standalone)
            DOCKER_CONTEXT="$DOCKER_CTX" "$RESOLVED_BUILDX_BIN" "${build_args[@]}"
            ;;
        kiri)
            kiri buildx "${build_args[@]}"
            ;;
    esac
}

ensure_up() {
    local arch="$1"
    image_exists "$arch" || build_image_for_arch "$arch"
    local svc="ci-${arch}"
    # 必须重定向 </dev/null，防止 docker compose up/exec 吞掉调用方 heredoc stdin 导致后续命令空转。
    compose_cmd "$arch" up -d --no-build "$svc" </dev/null >/dev/null
    compose_cmd "$arch" exec -T -u runner "$svc" bash -lc '[ -f /usr/local/cargo/config.toml ] || cp /home/runner/.cargo/config.toml /usr/local/cargo/config.toml' </dev/null >/dev/null 2>&1 || true
}

exec_in_repo() {
    local arch="$1"
    shift
    ensure_up "$arch"
    compose_cmd "$arch" exec -T -u runner "ci-${arch}" bash -lc "$*" </dev/null
}

exec_in_repo_stdin() {
    local arch="$1"
    shift
    # 先完整读入 stdin 并校验非空，再执行 ensure_up；即使容器工具触碰 stdin 也绝不静默跳过命令。
    local script_body=""
    script_body="$(cat)"
    [ -n "$script_body" ] || die "exec_in_repo_stdin 收到空脚本体（疑似 stdin 被吞掉）"
    ensure_up "$arch"
    printf '%s\n' "$script_body" | compose_cmd "$arch" exec -T -u runner "ci-${arch}" env "$@" bash -ls
}

has_target() {
    local list=",$1," item="$2"
    case "$list" in *,"$item",*|*,all,*) return 0 ;; *) return 1 ;; esac
}

clean_docker_target() {
    local arch="$1" deep="${2:-false}"
    local target_vol="zhuye_ci_target_${REPO_NAME}_${arch}"
    local sub_vol="zhuye_ci_subtarget_${REPO_NAME}_${arch}"
    if [ "$deep" = "true" ]; then
        compose_cmd "$arch" down --remove-orphans >/dev/null 2>&1 || true
        for v in "$target_vol" "$sub_vol"; do
            if docker --context "$DOCKER_CTX" volume inspect "$v" >/dev/null 2>&1; then
                docker --context "$DOCKER_CTX" volume rm "$v" >/dev/null
                echo "  ✓ 已删除 Docker target 卷: ${v}（保留 registry/sccache/cef 卷）"
            fi
        done
        return 0
    fi
    if docker --context "$DOCKER_CTX" volume inspect "$target_vol" >/dev/null 2>&1 && image_exists "$arch"; then
        docker --context "$DOCKER_CTX" run --rm -v "${target_vol}:/t" "zhuye-cross-ci:ubuntu24.04-${arch}" \
            bash -lc 'rm -rf /t/*/build /t/*/*/build /t/*/incremental /t/*/*/incremental /t/llvm-cov-target /t/tmp /t/*/examples /t/*/*/examples' \
            2>/dev/null || true
        echo "  ✓ 已修剪 Docker target 构建缓存: $target_vol"
    fi
}

run_check() {
    local arch="$1" mode="$2" targets="$3" with_pkg="$4" pkg_profile="$5" fetch_audit="$6"
    echo "── ZhuYe-Desktop Docker 跨平台检查: arch=${arch} | mode=${mode} | targets=${targets} | with_pkg=${with_pkg} (${pkg_profile}) ──"
    if has_target "$targets" "linux"; then
        exec_in_repo_stdin "$arch" \
            "ZHUYE_MODE=$mode" \
            "ZHUYE_WITH_PKG=$with_pkg" \
            "ZHUYE_PKG_PROFILE=$pkg_profile" \
            "ZHUYE_FETCH_AUDIT=$fetch_audit" <<'EOF'
set -euo pipefail
echo "── [desktop/linux] metadata + fmt + clippy (6 crates + gpui/test-support) ──"
cargo metadata --no-deps --format-version 1 --quiet >/dev/null
cargo fmt -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui -- --check
cargo clippy --locked -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets

if [ "$ZHUYE_MODE" = "full" ]; then
    echo "── [desktop/linux-full] 全量顺序检查（单步失败不中断后续验证，末位统一汇总非零退出） ──"
    LINUX_PASSED=()
    LINUX_FAILED=()
    LINUX_RC=0
    REL_JOBS="${ZHUYE_DOCKER_RELEASE_JOBS:-2}"

    run_linux_step() {
        local step_name="$1"
        shift
        echo "── [desktop/linux-full] 开始: ${step_name} ──"
        if "$@"; then
            LINUX_PASSED+=("$step_name")
        else
            local rc=$?
            echo "✗ [desktop/linux-full] 步骤失败: ${step_name} (exit=${rc})" >&2
            LINUX_FAILED+=("${step_name}(exit=${rc})")
            LINUX_RC=1
        fi
    }

    run_linux_gates() {
        GATE_STRICT=1 BACKEND_COVERAGE=0 BACKEND_LOCKED=1 BACKEND_SKIP_FMT=1 FRONTEND_SKIP_CHECK=1 E2E_REQUIRED=1 \
            bash tests/run_all.sh static frontend backend e2e
    }

    run_linux_gateway() {
        GATE_STRICT=1 ZHUYE_E2E_JOBS=4 bash tests/run_all.sh e2e-gateway
    }

    run_linux_audit() {
        if ! command -v cargo-audit >/dev/null 2>&1; then
            echo "提示: 容器镜像未安装 cargo-audit，跳过"
            return 0
        fi
        local audit_json rc=0 db_dir="${CARGO_HOME:-/usr/local/cargo}/advisory-db"
        audit_json="$(mktemp)"
        local args=(audit --format json --deny warnings)
        if [ "$ZHUYE_FETCH_AUDIT" != "true" ] && [ -d "${db_dir}/.git" ]; then
            args=(audit --no-fetch --stale --format json --deny warnings)
        fi
        set +e
        cargo "${args[@]}" > "$audit_json"
        rc=$?
        set -e
        if [ ! -s "$audit_json" ]; then
            rm -f "$audit_json"
            if [ "$ZHUYE_FETCH_AUDIT" = "true" ]; then
                echo "FAIL: cargo audit 未生成报告 (rc=${rc})" >&2
                return 1
            fi
            echo "提示: 容器内无法联网更新 advisory-db 且无本地缓存 (rc=${rc})，跳过本次离线 audit"
            return 0
        fi
        python3 - "$audit_json" <<'PYEOF'
import json, sys
data = json.loads(open(sys.argv[1], encoding="utf-8").read())
vulns = (data.get("vulnerabilities") or {}).get("list") or []
warnings = data.get("warnings") or {}
warn_summary = {k: len(v) for k, v in warnings.items() if v}
if vulns:
    for entry in vulns:
        adv = entry.get("advisory") or {}
        pkg = entry.get("package") or {}
        print(f"FAIL: {pkg.get('name')}@{pkg.get('version')} {adv.get('id')}: {adv.get('title')}", file=sys.stderr)
    raise SystemExit(1)
print(f"Linux cargo-audit 零漏洞通过 (非漏洞告警: {warn_summary or '无'})")
PYEOF
        rm -f "$audit_json"
    }

    run_linux_pkg() (
        export CARGO_BUILD_JOBS="$REL_JOBS"
        local build_args=(--locked --bundles=deb,appimage)
        local profile_dir="release"
        if [ "$ZHUYE_PKG_PROFILE" = "fast" ]; then
            build_args+=(--fast)
            profile_dir="release-fast"
        fi
        rm -rf "/workspace/target/${profile_dir}/bundle/deb" "/workspace/target/${profile_dir}/bundle/appimage" 2>/dev/null || true
        bash scripts/build.sh "${build_args[@]}"
        ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=deb,appimage GATE_STRICT=1 \
            DIST_DIR="target/${profile_dir}/bundle" LIBGL_ALWAYS_SOFTWARE=1 \
            bash tests/run_all.sh artifact
        local stage_tmp
        stage_tmp="$(mktemp -d)"
        trap 'rm -rf "$stage_tmp"' EXIT
        bash tests/artifact/stage.sh "target/${profile_dir}/bundle" deb,appimage "$stage_tmp"
        rm -rf "$stage_tmp"
        trap - EXIT
        ZHUYE_PERF_BIN="target/${profile_dir}/zhuye-desktop" \
            ZHUYE_PERF_CARGO_PROFILE="${profile_dir}" \
            LIBGL_ALWAYS_SOFTWARE=1 \
            python3 tests/performance.py
        rm -rf "/workspace/target/${profile_dir}/build" "/workspace/target/${profile_dir}/incremental" 2>/dev/null || true
    )

    run_linux_step "L1+L2+L3+L5(xvfb)" run_linux_gates
    run_linux_step "e2e-gateway(12组36场景)" run_linux_gateway
    run_linux_step "cargo-audit" run_linux_audit

    # Kiri 虚拟盘容量有限，重型打包前清理 debug 中间构建缓存防止 ENOSPC。
    rm -rf /workspace/target/debug/build /workspace/target/debug/incremental /tmp/zhuye-* /tmp/pytest-of-* 2>/dev/null || true

    if [ "$ZHUYE_WITH_PKG" = "true" ]; then
        run_linux_step "linux-pkg(deb+appimage+L4+perf)" run_linux_pkg
    fi

    rm -rf /tmp/zhuye-* /tmp/pytest-of-* 2>/dev/null || true

    echo "── [desktop/linux-full] 分项汇总: 通过 ${#LINUX_PASSED[@]} / 失败 ${#LINUX_FAILED[@]} ──"
    if [ "${#LINUX_PASSED[@]}" -gt 0 ]; then
        printf '  [PASS] %s\n' "${LINUX_PASSED[@]}"
    fi
    if [ "${#LINUX_FAILED[@]}" -gt 0 ]; then
        printf '  [FAIL] %s\n' "${LINUX_FAILED[@]}"
        if ! ([ -r /sys/kernel/security/lsm ] && grep -qw landlock /sys/kernel/security/lsm 2>/dev/null); then
            echo "  ⚠ 环境诊断: 当前容器内核未启用 Landlock LSM（/sys/kernel/security/lsm 缺失 landlock），且无特权容器禁用 userns(bwrap)；若仅 e2e-gateway 沙箱 bash 用例失败，属 Kiri 内核限制（GitHub Actions ubuntu-latest 原生具备上述内核能力）。按反假绿纪律仍返回失败。" >&2
        fi
        exit "$LINUX_RC"
    fi
fi
EOF
    fi
    if has_target "$targets" "win-x64"; then
        exec_in_repo_stdin "$arch" <<'EOF'
set -euo pipefail
echo "── [desktop/win-x64] cargo xwin check (x86_64-pc-windows-msvc) ──"
cargo xwin check --locked -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets --target x86_64-pc-windows-msvc
EOF
    fi
    if has_target "$targets" "win-arm64"; then
        exec_in_repo_stdin "$arch" <<'EOF'
set -euo pipefail
echo "── [desktop/win-arm64] cargo xwin check (aarch64-pc-windows-msvc) ──"
(
    # cargo-xwin 默认注入 /imsvc（仅 clang-cl 识别），而 ring 在 aarch64-pc-windows-msvc 下
    # 会调用 GNU clang 编译 .S 汇编并拒收 /imsvc；在隔离 subshell 中改写为 -Xclang -internal-isystem -Xclang。
    eval "$(cargo xwin env --target aarch64-pc-windows-msvc 2>/dev/null | grep -v '^unset')"
    export CFLAGS_aarch64_pc_windows_msvc="${CFLAGS_aarch64_pc_windows_msvc//\/imsvc /-Xclang -internal-isystem -Xclang }"
    export CXXFLAGS_aarch64_pc_windows_msvc="${CXXFLAGS_aarch64_pc_windows_msvc//\/imsvc /-Xclang -internal-isystem -Xclang }"
    cargo check --locked -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets --target aarch64-pc-windows-msvc
)
EOF
    fi
    exec_in_repo "$arch" 'sccache --show-stats || true'
}

[ $# -gt 0 ] || usage 1
SUBCMD="$1"
shift

ARCH="amd64"
MODE="quick"
TARGETS="all"
WITH_PKG=false
PKG_PROFILE="fast"
FETCH_AUDIT=false
CLEAN_AFTER=false
DEEP=false
CLEAN_HOST=false
EXTRA_ARGS=()

while [ $# -gt 0 ]; do
    case "$1" in
        --arch)          ARCH="${2:?--arch 需要参数}"; shift 2 ;;
        --arch=*)        ARCH="${1#--arch=}"; shift ;;
        --mode)          MODE="${2:?--mode 需要参数}"; shift 2 ;;
        --mode=*)        MODE="${1#--mode=}"; shift ;;
        --targets)       TARGETS="${2:?--targets 需要参数}"; shift 2 ;;
        --targets=*)     TARGETS="${1#--targets=}"; shift ;;
        --with-pkg)      WITH_PKG=true; shift ;;
        --pkg-profile)   PKG_PROFILE="${2:?--pkg-profile 需要参数}"; shift 2 ;;
        --pkg-profile=*) PKG_PROFILE="${1#--pkg-profile=}"; shift ;;
        --fetch-audit)   FETCH_AUDIT=true; shift ;;
        --clean-after)   CLEAN_AFTER=true; shift ;;
        --deep)          DEEP=true; shift ;;
        --host)          CLEAN_HOST=true; shift ;;
        -h|--help)       usage 0 ;;
        --)              shift; EXTRA_ARGS=("$@"); break ;;
        *)               die "未知参数: $1" ;;
    esac
done

case "$PKG_PROFILE" in
    fast|release) ;;
    *) die "未知 --pkg-profile: ${PKG_PROFILE}（可选: fast / release）" ;;
esac

ensure_kiri_ready

case "$SUBCMD" in
    build-image)
        for a in $(expand_arches "$ARCH"); do build_image_for_arch "$a"; done
        ;;
    up)
        [ "$ARCH" != "all" ] || die "up 请指定 amd64 或 arm64"
        ensure_up "$ARCH"
        echo "✓ 容器已就绪: zhuye-ci-${REPO_NAME}-${ARCH}"
        ;;
    down)
        for a in $(expand_arches "$ARCH"); do
            compose_cmd "$a" down --remove-orphans >/dev/null 2>&1 || true
            echo "✓ 已停止并移除容器（保留持久化卷）: zhuye-ci-${REPO_NAME}-${a}"
        done
        ;;
    shell)
        [ "$ARCH" != "all" ] || die "shell 请指定 amd64 或 arm64"
        ensure_up "$ARCH"
        compose_cmd "$ARCH" exec -u runner "ci-${ARCH}" bash
        ;;
    exec)
        [ "$ARCH" != "all" ] || die "exec 请指定 amd64 或 arm64"
        [ "${#EXTRA_ARGS[@]}" -gt 0 ] || die "exec 请在 -- 后传入命令"
        cmd_str="$(printf '%q ' "${EXTRA_ARGS[@]}")"
        exec_in_repo "$ARCH" "$cmd_str"
        ;;
    check)
        [ "$ARCH" != "all" ] || die "check 请指定 amd64 或 arm64"
        run_check "$ARCH" "$MODE" "$TARGETS" "$WITH_PKG" "$PKG_PROFILE" "$FETCH_AUDIT"
        if $CLEAN_AFTER; then clean_docker_target "$ARCH" false; fi
        ;;
    pkg)
        [ "$ARCH" != "all" ] || die "pkg 请指定 amd64 或 arm64"
        exec_in_repo_stdin "$ARCH" "ZHUYE_PKG_PROFILE=$PKG_PROFILE" <<'EOF'
set -euo pipefail
export CARGO_BUILD_JOBS="${ZHUYE_DOCKER_RELEASE_JOBS:-2}"
build_args=(--locked --bundles=deb,appimage)
profile_dir="release"
if [ "$ZHUYE_PKG_PROFILE" = "fast" ]; then
    build_args+=(--fast)
    profile_dir="release-fast"
fi
bash scripts/build.sh "${build_args[@]}"
ARTIFACT_REQUIRED=1 ARTIFACT_EXPECTED=deb,appimage GATE_STRICT=1 \
    DIST_DIR="target/${profile_dir}/bundle" LIBGL_ALWAYS_SOFTWARE=1 \
    bash tests/run_all.sh artifact
stage_tmp="$(mktemp -d)"
trap 'rm -rf "$stage_tmp"' EXIT
bash tests/artifact/stage.sh "target/${profile_dir}/bundle" deb,appimage "$stage_tmp"
rm -rf "$stage_tmp"
trap - EXIT
ZHUYE_PERF_BIN="target/${profile_dir}/zhuye-desktop" \
    ZHUYE_PERF_CARGO_PROFILE="${profile_dir}" \
    LIBGL_ALWAYS_SOFTWARE=1 \
    python3 tests/performance.py
EOF
        if $CLEAN_AFTER; then clean_docker_target "$ARCH" false; fi
        ;;
    gc)
        for a in $(expand_arches "$ARCH"); do clean_docker_target "$a" "$DEEP"; done
        if $CLEAN_HOST; then (cd "$ROOT" && bash scripts/gc.sh gc-deep); fi
        ;;
    *)
        die "未知子命令: ${SUBCMD}（运行 --help 查看用法）"
        ;;
esac
