#!/usr/bin/env bash
# 本地实模型真窗口演练。默认不读取模型配置或启动窗口。
set -u
umask 077
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../e2e" && pwd)"
source "$HERE/../lib.sh"
source "$HERE/scenario-runner.sh"
suite_begin 'live-window'
if [ "${ZHUYE_LIVE:-0}" != 1 ]; then
    if [ -n "${E2E_LIVE_SCENARIOS:-}" ]; then
        tcase '显式实模型窗口场景需要 ZHUYE_LIVE=1' false
    else
        tskip '实模型窗口场景' '未设 ZHUYE_LIVE=1'
    fi
    tfinish
    exit $?
fi
PLATFORM="$(uname -s)"
config="${E2E_LIVE_CONFIG:-}"
case "$PLATFORM" in
    MINGW*|MSYS*|CYGWIN*)
        source "$HERE/windows-env.sh"
        if [ -n "$config" ]; then config="$(windows_shell_path "$config")" || config=""; fi
        ;;
esac
if [ ! -f "$config" ]; then
    tcase '实模型配置文件存在' false
    tfinish
    exit 1
fi
config_dir="$(cd "$(dirname "$config")" && pwd)" || exit 1
# 不保留含模型配置、会话和原始 trace 的隔离目录。
export E2E_LIVE_CONFIG="$config_dir/$(basename "$config")" E2E_LIVE_MODE=1 E2E_KEEP=0
run_window_scenarios
tfinish
