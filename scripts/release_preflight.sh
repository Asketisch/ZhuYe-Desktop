#!/usr/bin/env bash
# scripts/release_preflight.sh —— ZhuYe-Desktop 发布前本地终检门禁（仅严谨发版时执行，平时不增负）。
#
# 用法:
#   ./scripts/release_preflight.sh             # 标准发版终检:静态层 + runner 自测 + YAML + fmt + 6 crate clippy
#   ./scripts/release_preflight.sh --fast      # 秒级纯静态终检:tests/static/run.sh + runner 自测 + YAML + fmt
#   ./scripts/release_preflight.sh --full      # 全量深度终检:标准 + static/frontend/backend + e2e-gateway + build --dry-run
#
# 选项:
#   --skip-static-selftests   跳过 tests/static/*.test.sh（单测防递归用）
#   --docker                  追加在 Docker 容器内运行跨平台检查（Linux clippy + Windows MSVC xwin）
#   --docker-full             在 Docker 容器内运行全量门禁（含 static/frontend/backend/e2e/e2e-gateway）
#   --docker-arch=<arch>      指定 Docker 架构（amd64 / arm64，默认 amd64）
#   -h, --help                显示帮助

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

MODE="standard"
SKIP_STATIC_SELFTESTS=false
DOCKER_MODE=""
DOCKER_ARCH="amd64"

for arg in "$@"; do
  case "$arg" in
    --fast) MODE="fast" ;;
    --standard) MODE="standard" ;;
    --full) MODE="full" ;;
    --skip-static-selftests) SKIP_STATIC_SELFTESTS=true ;;
    --docker) DOCKER_MODE="quick" ;;
    --docker-full) DOCKER_MODE="full" ;;
    --docker-arch=*) DOCKER_ARCH="${arg#--docker-arch=}" ;;
    -h|--help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "FAIL: 未知参数 $arg" >&2; exit 2 ;;
  esac
done

step() {
  echo
  echo "── [preflight] $* ──"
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
print(f"YAML 语法解析通过（共 {len(files)} 个文件；提示: 建议再装 actionlint 检查表达式语义）")
PY
}

# ── 1. 秒级静态与调度器门禁 ────────────────────────────────────────────────
step "1/3 L1 静态审查 (docs-gate 口径)"
if $SKIP_STATIC_SELFTESTS || [ "${ZHUYE_IN_RELEASE_GATE_TEST:-0}" = "1" ]; then
  RUN_SELFTESTS=0 bash tests/static/run.sh
else
  GATE_STRICT=1 bash tests/static/run.sh
fi

step "2/3 调度器、可靠性选择器与发布门禁自测"
RUNNER_TESTS=(
  tests.test_runner
  tests.test_performance
  tests.verification.test_select_reliability
  tests.test_verify_scripts
)
# 单测调用 pre-push 门禁时跳过自我递归，避免嵌套无限重入。
if [ "${ZHUYE_IN_RELEASE_GATE_TEST:-0}" != "1" ]; then
  RUNNER_TESTS+=(tests.test_release_gate)
fi
python3 -m unittest -v "${RUNNER_TESTS[@]}"

# 本地预检打印选择器输出，不能丢弃。
echo "可靠性选择器冒烟（stores/reducer.rs）："
printf 'crates/gpui/src/stores/reducer.rs\n' \
  | python3 tests/verification/select_reliability.py --from-file -
if git rev-parse --verify "${ZHUYE_RELIABILITY_BASE:-origin/main}" >/dev/null 2>&1; then
  echo "可靠性选择器（相对 ${ZHUYE_RELIABILITY_BASE:-origin/main} 的变更）："
  python3 tests/verification/select_reliability.py --base "${ZHUYE_RELIABILITY_BASE:-origin/main}"
fi

step "3/3 Workflow YAML 与自有 6 crate 格式检查"
check_yaml_syntax
cargo fmt -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui -- --check

if [ "$MODE" = "fast" ]; then
  if [ -n "$DOCKER_MODE" ]; then
    step "Docker 跨平台检查 ($DOCKER_MODE / $DOCKER_ARCH)"
    DOCKER_SCRIPT="$ROOT/scripts/docker_ci.sh"
    [ -x "$DOCKER_SCRIPT" ] || { echo "FAIL: 未找到跨平台 Docker 脚本: $DOCKER_SCRIPT" >&2; exit 1; }
    "$DOCKER_SCRIPT" check --arch "$DOCKER_ARCH" --mode "$DOCKER_MODE"
  fi
  echo
  echo "✅ ZhuYe-Desktop release_preflight (--fast) 通过。"
  exit 0
fi

# ── 2. 标准发版终检：CI 同口径自有 crate Clippy（不设全局 RUSTFLAGS=-D warnings，遵循 Cargo.toml 契约）──
step "4/4 CI 同口径自有 crate Clippy 检查"
CARGO_INCREMENTAL=0 \
  cargo clippy --locked -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets

if [ "$MODE" != "full" ]; then
  if [ -n "$DOCKER_MODE" ]; then
    step "Docker 跨平台检查 ($DOCKER_MODE / $DOCKER_ARCH)"
    DOCKER_SCRIPT="$ROOT/scripts/docker_ci.sh"
    [ -x "$DOCKER_SCRIPT" ] || { echo "FAIL: 未找到跨平台 Docker 脚本: $DOCKER_SCRIPT" >&2; exit 1; }
    "$DOCKER_SCRIPT" check --arch "$DOCKER_ARCH" --mode "$DOCKER_MODE"
  fi
  echo
  echo "✅ ZhuYe-Desktop release_preflight (standard) 通过。"
  exit 0
fi

# ── 3. 深度发版终检（--full）：L1+L2+L3 + e2e-gateway + 打包预览 ──────────
step "5/5 深度发版终检 (static/frontend/backend + e2e-gateway + build --dry-run)"
GATE_STRICT=1 BACKEND_COVERAGE=0 BACKEND_LOCKED=1 bash tests/run_all.sh static frontend backend
GATE_STRICT=1 bash tests/run_all.sh e2e-gateway
bash scripts/build.sh --dry-run

if [ -n "$DOCKER_MODE" ]; then
  step "Docker 跨平台检查 ($DOCKER_MODE / $DOCKER_ARCH)"
  DOCKER_SCRIPT="$ROOT/scripts/docker_ci.sh"
  [ -x "$DOCKER_SCRIPT" ] || { echo "FAIL: 未找到跨平台 Docker 脚本: $DOCKER_SCRIPT" >&2; exit 1; }
  "$DOCKER_SCRIPT" check --arch "$DOCKER_ARCH" --mode "$DOCKER_MODE"
fi

echo
echo "✅ ZhuYe-Desktop release_preflight (--full) 全部通过。"
