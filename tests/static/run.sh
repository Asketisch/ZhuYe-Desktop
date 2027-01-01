#!/usr/bin/env bash
# tests/static/run.sh —— 静态审查层(发布门禁 L1，纯 Rust + GPUI 版本)。
#
# 退出码 0 = 全部通过。缺 node 时整层 SKIP(不算失败)。

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

cd "$ROOT"

suite_begin "static-audit"

if ! require_cmd node; then
    tskip "static-audit" "未安装 node,静态审查层跳过"
    tfinish
    exit 0
fi

# ── 1. 源码级交叉比对(Node 分析器)────────────────────────────────────────
ANALYZE_OUT="$RESULT_DIR/static-audit.analyze"
ANALYZE_LOG="$RESULT_DIR/static-audit-analyze.log"
rm -f "$ANALYZE_OUT"
analyze_status=0
node "$HERE/analyze.mjs" "$ANALYZE_OUT" > "$ANALYZE_LOG" 2>&1 || analyze_status=$?
if [ -s "$ANALYZE_OUT" ] && { { [ "$analyze_status" -eq 0 ] && ! grep -q $'^FAIL\t' "$ANALYZE_OUT"; } || { [ "$analyze_status" -eq 1 ] && grep -q $'^FAIL\t' "$ANALYZE_OUT"; }; }; then
    suite_absorb "$ANALYZE_OUT"
else
    tcase "静态分析器运行" false
    if [ -s "$ANALYZE_LOG" ]; then
        tail -20 "$ANALYZE_LOG" | sed 's/^/         │ /'
    fi
fi

# ── 2. 工作区成员版本号一致 ────────────────────────────────────────────────
workspace_version() {
    awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version = /{print; exit}' \
        "$ROOT/Cargo.toml" | cut -d'"' -f2
}

check_versions() {
    local cargo_root
    cargo_root="$(workspace_version)"
    [ -n "$cargo_root" ] || { echo "根 Cargo.toml [workspace.package] 缺少 version"; return 1; }
    for manifest in \
        "$ROOT/crates/plugin-api/Cargo.toml" \
        "$ROOT/crates/remote-ipc/Cargo.toml" \
        "$ROOT/crates/remote-host/Cargo.toml" \
        "$ROOT/crates/browser-ipc/Cargo.toml" \
        "$ROOT/crates/browser-host/Cargo.toml" \
        "$ROOT/crates/desktop-host/Cargo.toml" \
        "$ROOT/crates/gpui/Cargo.toml"
    do
        if ! grep -q '^version.workspace = true' "$manifest"; then
            echo "$manifest 未通过 version.workspace = true 继承根版本号 $cargo_root"
            return 1
        fi
    done
    local rc_manifest="$ROOT/plugins/remote-connect/plugin.toml"
    local rc_ver="n/a"
    if [ -f "$rc_manifest" ]; then
        rc_ver=$(awk '/^version = /{print; exit}' "$rc_manifest" | cut -d'"' -f2)
        if ! [[ "$rc_ver" =~ ^[0-9]+\.[0-9]+\.[0-9]+([+-][0-9A-Za-z.-]+)?$ ]]; then
            echo "plugins/remote-connect/plugin.toml 版本($rc_ver) 不是合法 SemVer"
            return 1
        fi
    fi
    echo "工作区成员版本一致:$cargo_root (Cargo.toml / plugin-api / remote-ipc / remote-host / browser-ipc / browser-host / desktop-host / gpui)；remote-connect 独立版本:$rc_ver"
    return 0
}
tcase "工作区版本号一致(Cargo.toml / desktop-host / gpui)" check_versions

# ── 3. CHANGELOG 覆盖当前版本 ────────────────────────────────────────────
check_changelog() {
    local version
    version="$(workspace_version)"
    [ -n "$version" ] || return 1
    if grep -qE "^## +v?${version}\b" docs/development/changelog.md; then
        echo "CHANGELOG 含 $version 条目"
        return 0
    fi
    echo "docs/development/changelog.md 缺少版本 $version 的条目(发布前需补 ## v$version)"
    return 1
}
tcase "CHANGELOG 覆盖当前版本" check_changelog

# ── 4. 能力矩阵新鲜度(审计到的 submodule commit 与实际一致)──────────────
check_capabilities_fresh() {
    local status marker full_sha sha
    status=$(git -C "$ROOT" submodule status zhuye-agent 2>/dev/null) || { echo "读不到 zhuye-agent submodule 状态"; return 1; }
    marker=${status:0:1}
    full_sha=${status:1:40}
    if [ "$marker" = '-' ] || [ "$marker" = 'U' ]; then
        echo "zhuye-agent submodule 未初始化或存在冲突"
        return 1
    fi
    if [ "$marker" != ' ' ] && [ "$marker" != '+' ]; then
        echo "zhuye-agent submodule 状态标记无效"
        return 1
    fi
    if [[ ! "$full_sha" =~ ^[[:xdigit:]]{40}$ ]]; then
        echo "zhuye-agent submodule 状态格式无效"
        return 1
    fi
    sha=${full_sha:0:7}
    if grep -Fq "> 最近审计：submodule \`$sha\`" docs/architecture/capabilities.md; then
        echo "docs/architecture/capabilities.md 最近审计版本为 $sha"
        return 0
    fi
    echo "docs/architecture/capabilities.md 的最近审计版本不是 $sha —— 能力矩阵尚未完整复审"
    return 1
}
tcase "能力矩阵与 submodule 版本一致" check_capabilities_fresh

# ── 4b. submodule 清单奇偶一致(跨 workspace 继承键完整)────────────────────
check_submodule_manifest_parity() {
    [ -f "$ROOT/zhuye-agent/Cargo.toml" ] || { echo "zhuye-agent/Cargo.toml 不存在 —— submodule 未初始化"; return 1; }
    node "$HERE/manifest-parity.mjs" "$ROOT/zhuye-agent/Cargo.toml" "$ROOT/Cargo.toml"
}
tcase "submodule 清单奇偶一致(workspace.dependencies 继承键)" check_submodule_manifest_parity

# ── 4c. 事件面与操作面奇偶校验 ───────────────────────────────────────────
tcase "事件面三方奇偶(EventMsg = GPUI reducer = events.json)" node "$HERE/event-parity.mjs"
tcase "提交操作奇偶(Rust Op = ops.json)" node "$HERE/op-parity.mjs"

# ── 5. 子模块指针已提交(未提交 = 发布产物不可复现)───────────────────────
check_submodule_committed() {
    if git -C "$ROOT" diff --quiet --ignore-submodules=none --submodule=short HEAD -- zhuye-agent 2>/dev/null; then
        echo "zhuye-agent submodule 指针已提交"
        return 0
    fi
    echo "zhuye-agent submodule 指针有未提交改动 —— 发布产物不可复现"
    return 1
}
tcase "submodule 指针已提交" check_submodule_committed

# ── 6. 仓库卫生:无垃圾文件入库 ───────────────────────────────────────────
check_no_junk() {
    local junk
    junk=$(git -C "$ROOT" ls-files | grep -E '(^|/)node_modules/|\.DS_Store$|^dist/|^target/' || true)
    if [ -z "$junk" ]; then
        echo "无垃圾文件入库"
        return 0
    fi
    echo "以下文件不应入库:$(echo "$junk" | head -5 | tr '\n' ' ')"
    return 1
}
tcase "无垃圾文件入库(node_modules / .DS_Store / dist / target)" check_no_junk

# ── 6b. 品牌名卫生:自有代码不出现第三方 agent 产品名 ────────────────────
check_brand_names() {
    local hits
    hits=$(git -C "$ROOT" ls-files \
        | grep -vE '^zhuye-agent/|^archive/|^tests/static/run\.sh|^docs/development/changelog\.md|^crates/|^scripts/|^tests/' \
        | xargs grep -lniE 'codex|magpie|claude[ _-]?code|codexmonitor|cursor review|cursor 式' 2>/dev/null || true)
    local crates_hits
    crates_hits=$(grep -rlniE 'codex|magpie|claude[ _-]?code|codexmonitor|cursor review|cursor 式' \
        "$ROOT/crates" 2>/dev/null || true)
    hits="$hits $crates_hits"
    local real=""
    for f in $hits; do
        [ -f "$f" ] || continue
        local leaked
        if [ "$f" = "$ROOT/crates/gpui/locales/strings.json" ]; then
            leaked=$(node -e '
                const d = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
                const re = /codex|magpie|claude[ _-]?code|codexmonitor|cursor review|cursor 式/i;
                const allow = /claude_code|"codex"|HarnessKind|claude-[a-z0-9]|anthropic|claude-plugin/i;
                for (const [k, v] of Object.entries(d)) {
                    if (k.startsWith("import.")) continue;
                    const txt = `${k} ${JSON.stringify(v)}`;
                    if (re.test(txt) && !allow.test(txt)) console.log(`${k}: ${txt}`);
                }
            ' "$f" 2>/dev/null || true)
        elif [[ "$f" == "$ROOT/crates/desktop-host/src/domain/session_import/"* || "$f" == "$ROOT/crates/gpui/src/ui/harness/dialogs/import_dialog"* ]]; then
            # 外部会话导入适配器/弹窗需精准识别与展示外部来源格式（依然拦截无关产品名如 magpie/cursor）。
            leaked=$(grep -niE 'codex|magpie|claude[ _-]?code|codexmonitor|cursor review|cursor 式' "$f" \
                | grep -viE 'claude_code|"codex"|HarnessKind|claude-[a-z0-9]|anthropic|claude-plugin|ImportSourceKind|ClaudeCode|Codex|codex::|mod codex|\.codex|codex_internal_context|codex_parses' || true)
        else
            leaked=$(grep -niE 'codex|magpie|claude[ _-]?code|codexmonitor|cursor review|cursor 式' "$f" \
                | grep -viE 'claude_code|"codex"|HarnessKind|claude-[a-z0-9]|anthropic|claude-plugin' || true)
        fi
        [ -n "$leaked" ] && real="$real$f: $(echo "$leaked" | head -2 | tr '\n' ' '); "
    done
    if [ -z "$real" ]; then
        echo "自有代码无第三方品牌名残留"
        return 0
    fi
    echo "发现第三方品牌名残留(注释/文案/测试数据须中性化):$real"
    return 1
}
tcase "品牌名卫生(codex / magpie / claude code)" check_brand_names

# ── 7. 架构与契约核心文档齐备 ───────────────────────────────────────────
check_docs_exist() {
    local missing=""
    for f in \
        docs/AGENTS.md \
        docs/architecture/protocol-bridge.md \
        docs/architecture/capabilities.md \
        docs/architecture/codebase-map.md \
        docs/development/changelog.md; do
        [ -s "$ROOT/$f" ] || missing="$missing $f"
    done
    if [ -z "$missing" ]; then
        echo "总索引 / 协议 / 能力 / 地图 / 变更日志核心文档齐备"
        return 0
    fi
    echo "缺失或为空:$missing"
    return 1
}
tcase "发布必备文档齐备" check_docs_exist
tcase "正式文档目录、双语链接与过期措辞卫生" node "$HERE/doc-hygiene.mjs"
tcase "Agent 使用清单、测试名与断言口径" node "$HERE/agent-usage.mjs"
tcase "缺陷回归登记与对应用例存在" node "$HERE/regressions.mjs"

# ── 8. 工具链与锁定文件 ──────────────────────────────────────────────────
check_toolchain() {
    if [ -s "$ROOT/rust-toolchain.toml" ] && [ -s "$ROOT/Cargo.toml" ] && [ -s "$ROOT/Cargo.lock" ]; then
        echo "工具链已锁定(rust-toolchain.toml + Cargo.toml + Cargo.lock)"
        return 0
    fi
    echo "缺少 rust-toolchain.toml / Cargo.toml / Cargo.lock —— 构建不可复现"
    return 1
}
tcase "工具链锁定" check_toolchain

# ── 9. 门禁自测(*.test.sh 全量执行)────────────────────────────────────
run_selftests() {
    local failed=0 script total=0
    for script in "$HERE"/*.test.sh; do
        [ -f "$script" ] || continue
        total=$((total + 1))
        local log="$RESULT_DIR/static-selftest-$(basename "$script").log"
        if ! RUN_SELFTESTS=0 bash "$script" > "$log" 2>&1; then
            echo "自测失败:$(basename "$script")"
            tail -10 "$log" | sed 's/^/         │ /'
            failed=1
        fi
    done
    if [ "$total" -eq 0 ]; then
        echo "目录里没有任何 *.test.sh —— 自测被整体移除了?"
        return 1
    fi
    if [ "$failed" -eq 0 ]; then
        echo "门禁自测全过(${total} 个)"
        return 0
    fi
    return 1
}
if [ "${RUN_SELFTESTS:-1}" = "1" ]; then
    tcase "门禁自测脚本(*.test.sh 全量执行)" run_selftests
fi

tfinish
