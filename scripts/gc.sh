#!/usr/bin/env bash
# gc.sh —— 回收 cargo 不会自动 GC 的陈旧中间产物占用的磁盘。
#
# cargo 对下列产物**从不**自动清理，随时间无界增长：
#   - <profile>/incremental/    增量编译缓存。dev 已在 [profile.dev] 关增量，
#                              但 release-fast(incremental=true) 与交叉 target
#                              (target/<triple>/{debug,release}/) 仍会持续生成。
#   - llvm-cov-target/          L3 后端覆盖率(cargo-llvm-cov)的重建树，报告型无门槛。
#   - debug/examples/           示例构建产物。
#
# 本脚本是「低痛感」默认档：只删缓存类产物，**不**触碰 deps/ 的 .rlib/.rmeta
# 与 .fingerprint，下次 cargo build 不会触发全量重编，只需补全缺失部分。
# 磁盘真正告急时用 gc-deep 再清 deps/（下次构建 ≈ 冷构建）。
#
# 用法：
#   bash scripts/gc.sh              # 默认：gc
#   bash scripts/gc.sh gc           # 显式：gc
#   bash scripts/gc.sh gc-deep      # gc + 清 target/debug/deps（下次构建 ≈ 冷构建）
#
# 与上游 ZhuYe `make gc` 的**有意偏离**（勿改回）：
#   上游 gc 还会删 target/debug/.fingerprint。经对照实验确认，删 .fingerprint
#   会让 cargo 把**所有**单元判为过期、下次构建全量重编依赖；而 .fingerprint
#   体积仅 ~38M。省盘收益可忽略、重编代价是整个 deps 树，故本脚本不删它。

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="$REPO_ROOT/target"

mode="${1:-gc}"
case "$mode" in
  gc|gc-deep) ;;
  *)
    echo "未知模式: ${mode}（支持 gc / gc-deep）" >&2
    exit 2
    ;;
esac

if [ ! -d "$TARGET" ]; then
  echo "target/ 不存在，无需 gc"
  exit 0
fi

# ── gc：缓存类产物与过期构建单元（不触发热代码全量重编）────────────────
# incremental 覆盖全部 profile（含 release-fast）与交叉 target（target/<triple>/<profile>/）。
rm -rf "$TARGET"/*/incremental "$TARGET"/*/*/incremental
# L3 覆盖率重建树（cargo-llvm-cov 的默认 target-dir）。
rm -rf "$TARGET"/llvm-cov-target
# 示例产物与临时目录。
rm -rf "$TARGET"/debug/examples "$TARGET"/tmp

# Cargo 1.100+ v2 build-dir 布局：清理超过 GC_DAYS（默认 7 天）的过期 <hash> 单元，保留热缓存。
GC_DAYS="${GC_DAYS:-7}"
for d in "$TARGET"/*/build "$TARGET"/*/*/build; do
  if [ -d "$d" ]; then
    find "$d" -mindepth 2 -maxdepth 2 -type d -mtime +"$GC_DAYS" -exec rm -rf {} + 2>/dev/null || true
    find "$d" -mindepth 1 -maxdepth 1 -type d -exec rmdir {} + 2>/dev/null || true
  fi
done

echo "✅ gc 完成：移除 incremental + llvm-cov-target + examples + >${GC_DAYS} 天过期构建单元（保留热单元）"

if [ "$mode" = "gc-deep" ]; then
  # ── gc-deep：清空全部中间 build/deps 目录（配合全局 sccache 可快速回填）────
  rm -rf "$TARGET"/debug/build "$TARGET"/release/build "$TARGET"/release-fast/build "$TARGET"/debug/deps
  echo "✅ gc-deep 完成：已清理 {debug,release,release-fast}/build 与 debug/deps（全局 sccache 可快速回填）"
fi
