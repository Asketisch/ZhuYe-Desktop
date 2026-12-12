#!/usr/bin/env bash
# scripts/create_tag.sh —— 一站式发版 tag：版本 bump + CHANGELOG 转正 + 提交 + 打 tag + 推送。
#
# 用法:
#   ./scripts/create_tag.sh             # 默认：当前版本末位 +1（0.0.8 → 0.0.9）
#   ./scripts/create_tag.sh 0.1.0       # 自定义版本（带 v 前缀亦可）
#   ./scripts/create_tag.sh --dry-run   # 只打印计划，不改动任何东西
#   ./scripts/create_tag.sh --no-push   # 本地提交 + 打 tag，但不推送
#   ./scripts/create_tag.sh --yes 0.1.0 # 跳过推送前确认

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CARGO_TOML="$ROOT/Cargo.toml"
CHANGELOG="$ROOT/docs/development/changelog.md"
SUBMODULE="$ROOT/zhuye-agent"

die() { echo "FAIL: $*" >&2; exit 1; }

cargo_version() {
  awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version = /{print; exit}' \
    "$CARGO_TOML" | cut -d'"' -f2
}

is_semver() {
  printf '%s' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'
}

DRY_RUN=false NO_PUSH=false ASSUME_YES=false VER_ARG=""
for arg in "$@"; do
  case "$arg" in
    --dry-run) DRY_RUN=true ;;
    --no-push) NO_PUSH=true ;;
    --yes|-y)  ASSUME_YES=true ;;
    -h|--help) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) [ -z "$VER_ARG" ] || die "只能指定一个版本，已收到：$VER_ARG 与 $arg"
       VER_ARG="$arg" ;;
  esac
done

BRANCH="$(git -C "$ROOT" rev-parse --abbrev-ref HEAD)"
[ "$BRANCH" = "main" ] || die "当前分支是 $BRANCH —— 本脚本只能在 main 分支使用。"
[ -z "$(git -C "$ROOT" status --porcelain)" ] || die "工作区不干净，请先提交或暂存。"

if git -C "$ROOT" fetch origin main --quiet 2>/dev/null; then
  BEHIND="$(git -C "$ROOT" rev-list --count main..origin/main)"
  [ "$BEHIND" = "0" ] || die "本地 main 落后 origin/main $BEHIND 个提交 —— 先 git pull。"
else
  echo "WARN: 无法 fetch origin（离线？）—— 跳过远端同步校验。"
fi

[ -z "$(git -C "$SUBMODULE" status --porcelain)" ] \
  || die "zhuye-agent submodule 内部有未提交改动 —— 核心改动回 ZhuYe 仓库提交。"
if git -C "$SUBMODULE" fetch origin --quiet 2>/dev/null; then
  [ -n "$(git -C "$SUBMODULE" branch -r --contains HEAD 2>/dev/null)" ] \
    || die "zhuye-agent 指向 $(git -C "$SUBMODULE" rev-parse --short HEAD)，未推送至 ZhuYe 远端。"
else
  echo "WARN: 无法 fetch ZhuYe 远端（离线？）—— 跳过 submodule 指针可达性校验。"
fi

CUR="$(cargo_version)"
[ -n "$CUR" ] || die "无法从 Cargo.toml 读取版本"

if [ -n "$VER_ARG" ]; then
  NEW="${VER_ARG#v}"
  is_semver "$NEW" || die "非法版本号：${VER_ARG}（应为 0.1.0 这样的三段式）"
else
  LAST="${CUR##*.}"
  printf '%s' "$LAST" | grep -Eq '^[0-9]+$' \
    || die "当前版本 $CUR 带预发布后缀，无法自动 +1 —— 请显式指定目标版本。"
  NEW="${CUR%.*}.$((LAST + 1))"
fi
[ "$NEW" != "$CUR" ] || die "目标版本 $NEW 与当前版本相同，无事可做。"

git -C "$ROOT" rev-parse -q --verify "refs/tags/v$NEW" > /dev/null \
  && die "tag v$NEW 已存在。"

# 变量后紧跟非 ASCII 字符时必须用 ${} 定界，否则 bash 会把 CJK 首字节并入变量名
echo "发版计划：${CUR} → ${NEW}，tag v${NEW}（分支 ${BRANCH}）"

if $DRY_RUN; then
  echo
  echo "── dry-run：将执行以下动作 ──"
  echo "  1. bump 版本：${CARGO_TOML}（全工作区成员 crate 走 workspace 继承）"
  echo "  2. cargo check --workspace 刷新 Cargo.lock"
  echo "  3. CHANGELOG「## 未发布」段改题为 ${NEW}，顶部补新「未发布」段"
  echo "  4. bash tests/static/run.sh"
  echo "  5. git commit + git tag -a v$NEW"
  $NO_PUSH && echo "  6. (--no-push) 不推送" \
            || echo "  6. git push origin main v$NEW"
  echo "dry-run 结束，未改动任何东西。"
  exit 0
fi

python3 - "$CARGO_TOML" "$CHANGELOG" "$CUR" "$NEW" "$(date +%F)" <<'PYEOF'
import pathlib, sys

cargo, changelog, old, new, today = sys.argv[1:6]

p = pathlib.Path(cargo)
lines, inside, done, out = p.read_text(encoding="utf-8").splitlines(keepends=True), False, False, []
for ln in lines:
    if ln.startswith("["):
        inside = ln.rstrip("\n") == "[workspace.package]"
    if inside and not done and ln.rstrip("\n") == f'version = "{old}"':
        ln, done = f'version = "{new}"\n', True
    out.append(ln)
assert done, f"{cargo} 的 [workspace.package] 段中未找到 version = \"{old}\""
p.write_text("".join(out), encoding="utf-8")

p = pathlib.Path(changelog)
text = p.read_text(encoding="utf-8")
marker = "## 未发布"
assert marker in text, "CHANGELOG 缺少「## 未发布」段 —— 请先补上再发版。"
head, rest = text.split(marker, 1)
next_h = rest.find("\n## ")
assert next_h > 0, "CHANGELOG「未发布」段之后找不到下一个版本段。"
body = rest[:next_h].strip("\n")
assert body and body not in ("(无)", "(待积累)"), "CHANGELOG「未发布」段为空。"
text = head + marker + "\n\n(无)\n\n" + f"## {new} — {today}\n\n{body}\n\n" + rest[next_h + 1:]
p.write_text(text, encoding="utf-8")
PYEOF

cargo check --workspace --quiet 2>/dev/null
[ "$(cargo_version)" = "$NEW" ] || die "Cargo.toml 复核失败。"
git -C "$ROOT" diff --quiet -- Cargo.lock \
  && die "Cargo.lock 未被刷新 —— 请手动执行 cargo check --workspace 后重试。"

( cd "$ROOT" && bash tests/static/run.sh ) || die "静态门禁未过 —— 修完再发版。"

git -C "$ROOT" add "$CARGO_TOML" Cargo.lock "$CHANGELOG"
git -C "$ROOT" commit -m "chore(release): v$NEW —— 版本 bump 与 CHANGELOG 转正"
git -C "$ROOT" tag -a "v$NEW" -m "烛夜桌面 v$NEW (Rust GPUI)"
echo "✓ 版本已提交，tag v$NEW 已创建。"

if $NO_PUSH; then
  echo "(--no-push) 未推送。后续手动执行：git push origin main v$NEW"
  exit 0
fi

if ! $ASSUME_YES; then
  read -r -p "确认推送？输入 yes 继续：" ans
  [ "$ans" = "yes" ] || { echo "已取消（tag 保留在本地）。"; exit 1; }
fi
git -C "$ROOT" push origin main "v$NEW"
echo "tag v$NEW 已推送。"
