#!/usr/bin/env bash
# tests/backend/run.sh —— 真后端能力覆盖层(发布门禁 L3)。
#
# 这一层测的是**真后端**:
#   0. `cargo metadata` —— submodule 跨 workspace 解析(继承键完整的权威校验);
#   1. `cargo fmt --check` —— 本仓库自有 crate 的格式(不检查 submodule);
#   2. `cargo clippy --workspace --all-targets` —— 警告拒绝;
#   3. `cargo test --workspace --all-targets` —— 单元测试 + **能力覆盖层**。
#
# ## 能力覆盖层是什么
#
# `plugin-api`、`desktop-host`、`browser-{ipc,host}`、`remote-{ipc,host}` 与 `gpui --features gpui/test-support` 的单元/集成测试
# 直接在隔离环境下驱动真实宿主机服务（`zhuye_desktop_host::services::*`）与
# `MinimalAgent` / `AgentThread` 引擎链路，校验真实状态迁移与协议序列化。
#
# 为什么必须有这一层:L2 无头 UI 测试重在 GPUI Store 与渲染交互，本层直接覆盖
# 纯 Rust 宿主服务、IPC/SHM 协议与并发/性能不变量，不遮掩后端回归。
#
# 隔离:HOME / cwd 指向进程专属临时目录，清除继承的 ZHUYE_HOME
# （见 `crates/desktop-host/src/state/agent.rs::ensure_isolated_zhuye_home`），不污染 `~/.zhuye`。
#
# 退出码 0 = 全部通过。

set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"

cd "$ROOT"

suite_begin "backend"

# 门禁批跑包含 clippy / --all-targets / --doc，默认关闭增量（与 CI 一致）以避免生成十余份一次性增量缓存。
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"

# Cargo 仍使用开发者已安装的工具链和依赖缓存，测试进程的数据目录则隔离。
run_isolated_cargo() (
    export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
    export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
    # 隔离 HOME 必须位于系统临时目录之外(所有平台同口径):沙箱按
    # workspace-write 口径放行系统临时目录,HOME 若落在 /tmp 下,
    # 「写 HOME 逃逸」用例(如 rejects_absolute_path_escape)的探针会被
    # 临时目录放行误判为允许 —— linux 实证;macOS 分支此前已单独规避,
    # 现统一放仓库 .test-results 下。
    mkdir -p "$ROOT/.test-results/backend-homes" || return 1
    make_isolated_env "$ROOT/.test-results/backend-homes" || return 1
    trap cleanup_isolated_env EXIT
    # 所有后端子进程的临时文件都在本次工作目录内，退出时一并清理。
    mkdir -p "$ISO_CWD/tmp" || return 1
    export TMPDIR="$ISO_CWD/tmp"
    # 固定空隔离环境中的 Git 默认分支；不读取开发者或系统配置。
    printf '[init]\n\tdefaultBranch = master\n' > "$HOME/.gitconfig"
    export GIT_CONFIG_GLOBAL="$HOME/.gitconfig"
    export GIT_CONFIG_NOSYSTEM=1
    # 子模块源文件的路径相对桌面工作区，insta 检测到的上游根会重复拼接。
    # 断言失败仍需报告，不能在子模块写入或自动接受快照。
    export INSTA_WORKSPACE_ROOT="$ROOT"
    export INSTA_UPDATE=no
    # MCP 子进程清除 npm 环境变量，只保留 HOME/PATH；配置文件也必须离线。
    printf 'offline=true\nregistry=http://127.0.0.1:9/\ncache=%s/.npm\n' "$HOME" > "$HOME/.npmrc"
    export npm_config_offline=true NPM_CONFIG_OFFLINE=true
    export npm_config_cache="$HOME/.npm" NPM_CONFIG_CACHE="$HOME/.npm"
    export npm_config_registry="http://127.0.0.1:9/" NPM_CONFIG_REGISTRY="http://127.0.0.1:9/"
    cargo "$@"
)

if ! require_cmd cargo; then
    tskip "backend" "未安装 cargo,真后端层跳过"
    tfinish
    exit 0
fi

# ── 0. 跨 workspace 解析(submodule 继承键的权威校验)────────────────────
# L1 的清单奇偶校验是纯文本近似;这里让 cargo 自己说话:核心 crate 的
# `workspace = true` 全部解析到根清单,任何一个缺键都会让 metadata 对
# **整个工作区**报错(升级 submodule 后首个会断的地方)。只解析不编译,
# 秒级完成,放最前面 —— 这里断了后面 fmt/clippy/test 全无意义。
tcase_log "cargo metadata(submodule 跨 workspace 解析)" \
    "$RESULT_DIR/backend-metadata.log" \
    cargo metadata --no-deps --format-version 1 --quiet

# ── 1. 格式（支持上游 fmt job 已通过时 via BACKEND_SKIP_FMT=1 跳过）──────────
if [ "${BACKEND_SKIP_FMT:-0}" != "1" ]; then
    tcase_log "cargo fmt --check(自有 crate)" \
        "$RESULT_DIR/backend-fmt.log" \
        cargo fmt -p plugin-api -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui -- --check
fi

LOCK_ARGS=()
if [ "${BACKEND_LOCKED:-0}" = "1" ]; then
    LOCK_ARGS=(--locked)
fi

# ── 2. clippy（统一 --features gpui/test-support，与下方 test/doctest 共用同一特征依赖树）──
tcase_log "cargo clippy(自有 crate --all-targets)" \
    "$RESULT_DIR/backend-clippy.log" \
    cargo clippy ${LOCK_ARGS[@]+"${LOCK_ARGS[@]}"} -p plugin-api -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets

# ── 3. 测试(单元 + 能力覆盖层，先于 --doc 以统一特征编译产物)───────────────
# 仅跑本仓库自有 crate，上游 zhuye-agent submodule 的 crate 由上游 CI 独立测试；--no-fail-fast 保留全貌。
tcase_log "cargo test(自有 crate 单元 + 集成测试)" \
    "$RESULT_DIR/backend-test.log" \
    run_isolated_cargo test ${LOCK_ARGS[@]+"${LOCK_ARGS[@]}"} --manifest-path "$ROOT/Cargo.toml" -p plugin-api -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets --no-fail-fast

# ── 4. 文档测试(rust-testing 技能:Testing Commands)─────────────────────
# `--all-targets` 不含 doctest(cargo 行为)—— 放在全目标测试之后并对齐相同特征，
# 直接复用已编译 .rlib，秒级验证自有 crate 的 `///` 示例。
tcase_log "cargo doc-test(/// 示例可编译可运行)" \
    "$RESULT_DIR/backend-doctest.log" \
    run_isolated_cargo test ${LOCK_ARGS[@]+"${LOCK_ARGS[@]}"} --manifest-path "$ROOT/Cargo.toml" -p plugin-api -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --doc

# cargo 在部分 CI 环境下强制带色输出(CARGO_TERM_COLOR / TTY 探测),下游
# 纯文本解析器都会被 ANSI 序列打断:ignored.awk 的 `/^Running /` 行首锚定
# 匹配不到带色行(→ 忽略项 binary 判空、可选演练被误记 SKIP),集成目标
# 检查的 `Running tests/<t>.rs` grep 同理(→ 77 个目标全判漏跑)。统一剥掉
# ANSI,产物与解析用同一份日志,不影响审查。
sed 's/\x1b\[[0-9;]*m//g' "$RESULT_DIR/backend-test.log" > "$RESULT_DIR/backend-test.log.clean" &&
    mv "$RESULT_DIR/backend-test.log.clean" "$RESULT_DIR/backend-test.log"

if [ -f "$RESULT_DIR/backend-test.log" ] && grep -qE '^failures:$|^test .* FAILED$|^thread .* panicked' "$RESULT_DIR/backend-test.log"; then
    echo "         │ ── 失败用例摘要（防止 --no-fail-fast 尾部截断掩盖）──"
    grep -n -E '^failures:$|^test .* FAILED$|^thread .* panicked|^---- .* stdout ----$' -A 10 "$RESULT_DIR/backend-test.log" | head -n 160 | sed 's/^/         │ /'
fi

# libtest 的 ignored 不影响 cargo 退出码，必须写入门禁结果。
# 两个 L6 入口及上游明确的外网演练由各自的可选路径负责；其他忽略项
# 是未执行的后端检查，严格门禁必须拒绝。
ignored_results="$RESULT_DIR/backend-ignored.analyze"
ignored_log="$RESULT_DIR/backend-ignored.log"
if awk -f "$HERE/ignored.awk" "$RESULT_DIR/backend-test.log" > "$ignored_results" 2> "$ignored_log"; then
    suite_absorb "$ignored_results"
    grep $'^INFO\t' "$ignored_results" >> "$RESULT_DIR/$SUITE_NAME.cases" || true
else
    tcase "Rust 测试忽略项解析器运行" false
    tail -20 "$ignored_log" | sed 's/^/         │ /'
fi

# Cargo 找不到测试目标时也可能成功退出；自有 crate 单元与集成测试目标必须实际运行。
check_integration_targets() {
    local missing="" target bin count=0
    for bin in zhuye_plugin_api zhuye_remote_ipc zhuye_remote_host zhuye_browser_ipc zhuye_browser_host zhuye_desktop_host zhuye_gpui; do
        if grep -q "Running .*${bin}-" "$RESULT_DIR/backend-test.log"; then
            count=$((count + 1))
        else
            missing="$missing $bin"
        fi
    done
    while IFS= read -r target; do
        if grep -qE "Running tests[/\\\\]${target}\.rs" "$RESULT_DIR/backend-test.log"; then
            count=$((count + 1))
        else
            missing="$missing $target"
        fi
    done < <(find "$ROOT/crates" -path '*/tests/*.rs' -maxdepth 3 -exec basename {} .rs \; 2>/dev/null | sort -u)
    if [ -n "$missing" ]; then
        echo "未运行的桌面测试目标:$missing"
        return 1
    fi
    echo "桌面测试目标全部运行($count 项)"
}
tcase "桌面集成测试目标全部运行" check_integration_targets

# 能力覆盖层的规模报出来 —— 报告里能直接看到真后端验了多少条命令。
if [ -f "$RESULT_DIR/backend-test.log" ]; then
    # 注意 grep -c 零匹配时输出 "0" 且退出码 1 —— 不能写 `|| echo 0`
    # (会把 "0\n0" 塞进变量,整数比较直接报错)。
    cap_count=$(grep -c '^test .* \.\.\. ok$' "$RESULT_DIR/backend-test.log" 2>/dev/null || true)
    cap_count=${cap_count:-0}
    if [ "$cap_count" -gt 0 ] 2>/dev/null; then
        echo "  ↳ 本次通过用例:$cap_count 条"
    fi
fi

# ── 5. 行覆盖报告(rust-testing 技能:Test Coverage;可选,装了才跑)───────
# 只出报告不设硬门槛:当前基线未知,先让数字进审查报告,阈值另议。
# llvm-cov 要以覆盖旗标重编全部 target,耗时长 —— 缺工具时跳过不算败。
if [ "${BACKEND_COVERAGE:-1}" = 0 ]; then
    echo "  [INFO] BACKEND_COVERAGE=0，未生成可选覆盖率报告"
    printf 'INFO\tcargo llvm-cov 行覆盖报告\tBACKEND_COVERAGE=0，未生成可选报告\n' >> "$RESULT_DIR/$SUITE_NAME.cases"
elif command -v cargo-llvm-cov >/dev/null 2>&1; then
    tcase_log "cargo llvm-cov 行覆盖报告(报告型,无门槛)" \
        "$RESULT_DIR/backend-coverage.log" \
        run_isolated_cargo llvm-cov --manifest-path "$ROOT/Cargo.toml" -p plugin-api -p remote-ipc -p remote-host -p browser-ipc -p browser-host -p desktop-host -p gpui --features gpui/test-support --all-targets --summary-only
else
    # 可选报告不是发布检查项，不计入门禁跳过；严格模式只针对实际要求的检查。
    echo "  [INFO] 未安装 cargo-llvm-cov，未生成可选覆盖率报告"
    printf 'INFO\tcargo llvm-cov 行覆盖报告\t未安装，未生成可选报告\n' >> "$RESULT_DIR/$SUITE_NAME.cases"
fi

tfinish
