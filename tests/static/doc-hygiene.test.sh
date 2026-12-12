#!/usr/bin/env bash
# 自测 doc-hygiene.mjs：在隔离临时树中验证正例通过，以及断链、孤儿文档、
# 缺双语配对、英文误链中文版与过期措辞五类负例均能准确失败。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

make_valid_tree() {
    local dir="$1"
    rm -rf "$dir"
    mkdir -p "$dir/docs/architecture" "$dir/docs/development"
    cat > "$dir/docs/AGENTS.md" <<'EOF'
# docs/
- [arch](architecture/architecture.md) · [arch-en](architecture/architecture.en.md)
- [changelog](development/changelog.md)
EOF
    cat > "$dir/docs/architecture/architecture.md" <<'EOF'
# 架构
参见 [changelog](../development/changelog.md)。
EOF
    cat > "$dir/docs/architecture/architecture.en.md" <<'EOF'
# Architecture
<a href="architecture.md">中文</a> · <b>English</b>
See [changelog](../development/changelog.md#top).
EOF
    cat > "$dir/docs/development/changelog.md" <<'EOF'
# Changelog
## Unreleased
历史记录允许保留旧路径说明，例如 `src-tauri/` 迁移前记录。
EOF
}

# 1. 正例：健康双语目录通过
make_valid_tree "$TMP/ok"
node "$HERE/doc-hygiene.mjs" --root "$TMP/ok" >/dev/null

# 2. 负例：断链失败
make_valid_tree "$TMP/broken"
echo "参见 [不存在](architecture/missing.md)" >> "$TMP/broken/docs/architecture/architecture.md"
if node "$HERE/doc-hygiene.mjs" --root "$TMP/broken" >/dev/null 2>&1; then
    echo "期望断链失败但通过了" >&2; exit 1
fi

# 3. 负例：孤儿文档（未入 docs/AGENTS.md）与缺英文配对失败
make_valid_tree "$TMP/orphan"
echo "# Extra" > "$TMP/orphan/docs/architecture/orphan.md"
if node "$HERE/doc-hygiene.mjs" --root "$TMP/orphan" >/dev/null 2>&1; then
    echo "期望孤儿文档/缺配对失败但通过了" >&2; exit 1
fi

# 4. 负例：英文版错链中文版或带中文锚点失败
make_valid_tree "$TMP/enlink"
cat > "$TMP/enlink/docs/AGENTS.md" <<'EOF'
- [arch](architecture/architecture.md) · [arch-en](architecture/architecture.en.md)
- [other](architecture/other.md) · [other-en](architecture/other.en.md)
- [changelog](development/changelog.md)
EOF
echo "# 另一篇" > "$TMP/enlink/docs/architecture/other.md"
echo "# Other" > "$TMP/enlink/docs/architecture/other.en.md"
echo "See [other](other.md)." >> "$TMP/enlink/docs/architecture/architecture.en.md"
if node "$HERE/doc-hygiene.mjs" --root "$TMP/enlink" >/dev/null 2>&1; then
    echo "期望英文版互链中文文档失败但通过了" >&2; exit 1
fi

# 5. 负例：过期技术栈措辞失败
make_valid_tree "$TMP/stale"
echo "桌面前端使用 src-tauri/commands 构建。" >> "$TMP/stale/docs/architecture/architecture.md"
if node "$HERE/doc-hygiene.mjs" --root "$TMP/stale" >/dev/null 2>&1; then
    echo "期望过期技术栈措辞失败但通过了" >&2; exit 1
fi

echo "doc-hygiene.test.sh: 全部正负自测通过"
