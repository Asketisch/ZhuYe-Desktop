#!/usr/bin/env bash
# 校验 scripts/build.sh 的 macOS C++ 工具链自愈契约（repair_macos_cxx_stdlib）。
#
# 背景：AppleClang 在 Darwin 上只把「开发者目录」下的 usr/include/c++/v1 当作
# C++ 标准库头搜索路径且不回退 SDK 副本；历史 Command Line Tools 升级残留可能
# 把该目录覆盖成只含个位数残片的空壳（目录仍在 → clang 不回退），导致所有
# C++ 目标报 "'atomic' file not found"，编译 CEF wrapper 首当其冲。
#
# 本自测直接抽取 scripts/build.sh 中的真实实现（不复制代码），验证：
#   1. 正常工具链下自愈为幂等空操作，标准库头确实可解析；
#   2. 标准库头不可用时自愈生效，修复后 <atomic>/<map>/<cassert>/<type_traits> 必须可编译；
#   3. 标准库头不可用且无任何可用候选时 Fail-Closed（非零退出 + 明确处置指引）；
#   4. 实现不得依赖完整 Xcode（不得出现 xcode-select --install 之类的安装动作）。
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

BASH_BIN="/bin/bash"
[ -x "$BASH_BIN" ] || BASH_BIN="bash"

BUILD_SH="scripts/build.sh"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/zhuye-selfheal.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

# ── 契约 0：语法与「不依赖完整 Xcode」 ────────────────────────────────
"$BASH_BIN" -n "$BUILD_SH" || fail "build.sh 语法检查未通过"

if grep -Eq 'xcode-select[[:space:]]+--install|xcodebuild[[:space:]]+-install' "$BUILD_SH"; then
  fail "build.sh 出现安装 Xcode 的动作 —— 自愈必须免安装完整 Xcode"
fi

for symbol in macos_cxx_stdlib_probe repair_macos_cxx_stdlib CPLUS_INCLUDE_PATH; do
  grep -q "$symbol" "$BUILD_SH" || fail "build.sh 缺少自愈契约符号: ${symbol}"
done

# ── 抽取真实实现到临时 harness ───────────────────────────────────────
# 取 make_stage_dir 与两个自愈函数的原文，避免测试与实现漂移。
HARNESS="$WORK_DIR/harness.sh"
sed -n '/^make_stage_dir() {/,/^OS_NAME="/p' "$BUILD_SH" | sed '$d' > "$HARNESS"

for symbol in "macos_cxx_stdlib_probe()" "repair_macos_cxx_stdlib()"; do
  grep -q "^${symbol}" "$HARNESS" || fail "未能从 build.sh 抽取实现: ${symbol}"
done

# harness 追加：平台标识、清理桩、被测调用与注入结果回显。
cat >> "$HARNESS" <<'HARNESS_EOF'

STAGE_DIRS=()
PLATFORM="macos"
repair_macos_cxx_stdlib
printf 'INJECTED=%s\n' "${CPLUS_INCLUDE_PATH:-}"
HARNESS_EOF

PROBE_SRC="$WORK_DIR/probe.cc"
cat > "$PROBE_SRC" <<'PROBE_EOF'
#include <atomic>
#include <map>
#include <cassert>
#include <type_traits>
int main() {
  std::atomic<int> c{0};
  std::map<int, int> m;
  m[c.load()] = 1;
  assert(!m.empty());
  return static_cast<int>(m.size());
}
PROBE_EOF

CXX_BIN="c++"
[ -x /usr/bin/c++ ] && CXX_BIN="/usr/bin/c++"

# ── 契约 1/2：自愈后标准库头必须真的可编译 ────────────────────────────
HARNESS_OUT="$WORK_DIR/harness.out"
if ! "$BASH_BIN" "$HARNESS" > "$HARNESS_OUT" 2>&1; then
  cat "$HARNESS_OUT" >&2
  fail "repair_macos_cxx_stdlib 在本机正常路径下非零退出"
fi

INJECTED="$(sed -n 's/^INJECTED=//p' "$HARNESS_OUT" | head -n 1)"

# 注入过的路径必须真的含标准头特征文件（防注入无效路径造成假绿）
if [ -n "$INJECTED" ]; then
  for injected in $(printf '%s' "$INJECTED" | tr ':' ' '); do
    for header in atomic map cassert type_traits; do
      [ -f "${injected}/${header}" ] || fail "注入的 CPLUS_INCLUDE_PATH 缺少标准头: ${header}（${injected}）"
    done
  done
fi

# 后置断言：自愈之后 <atomic>/<map>/<cassert>/<type_traits> 必须可编译
#（真实工具链下为幂等空操作；损坏工具链下走 SDK 回退路径）。
if [ -n "$INJECTED" ]; then
  CPLUS_INCLUDE_PATH="$INJECTED" "$CXX_BIN" -std=c++17 -x c++ -fsyntax-only "$PROBE_SRC" >/dev/null 2>&1 || {
    cat "$HARNESS_OUT" >&2
    fail "自愈执行后 <atomic>/<map>/<cassert>/<type_traits> 仍不可编译"
  }
else
  "$CXX_BIN" -std=c++17 -x c++ -fsyntax-only "$PROBE_SRC" >/dev/null 2>&1 || {
    cat "$HARNESS_OUT" >&2
    fail "自愈未注入任何路径，且标准库头不可用"
  }
fi

# ── 契约 3：标准库头不可用且无候选 → Fail-Closed ──────────────────────
# 用「恒失败编译器」模拟工具链彻底不可用：任何候选目录都无法通过复探，
# 自愈必须报错退出而非静默放行（防假绿）。
FAIL_CXX="$WORK_DIR/fail-cxx"
cat > "$FAIL_CXX" <<'FAIL_EOF'
#!/usr/bin/env bash
echo "simulated broken toolchain" >&2
exit 1
FAIL_EOF
chmod +x "$FAIL_CXX"

FAIL_OUT="$WORK_DIR/fail.out"
if CXX="$FAIL_CXX" "$BASH_BIN" "$HARNESS" > "$FAIL_OUT" 2>&1; then
  cat "$FAIL_OUT" >&2
  fail "标准库头不可用且无候选时应当 Fail-Closed，却静默返回 0"
fi
grep -q "ERROR" "$FAIL_OUT" || {
  cat "$FAIL_OUT" >&2
  fail "Fail-Closed 路径缺少 ERROR 说明"
}
grep -q "CPLUS_INCLUDE_PATH" "$FAIL_OUT" || {
  cat "$FAIL_OUT" >&2
  fail "Fail-Closed 路径缺少手动处置指引（CPLUS_INCLUDE_PATH）"
}

echo "PASS: build.sh macOS C++ 工具链自愈契约已验证"
