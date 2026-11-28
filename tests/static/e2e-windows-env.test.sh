#!/usr/bin/env bash
# 校验原生路径独立于 Git Bash 的路径，以及进程树清理所用的原生 PID。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"
source "$HERE/../e2e/windows-env.sh"

suite_begin "e2e-windows-env"

check_isolation() (
    make_isolated_env || return 1
    trap 'cd "$ROOT"; cleanup_isolated_env' EXIT
    cygpath() {
        [ "$1" = -am ] && [ "$2" = "$ISO_HOME" ] || return 1
        echo 'C:/Test Workspace/isolated home'
    }
    configure_windows_isolation &&
        [ "$HOME" = "$ISO_HOME" ] &&
        [ "$USERPROFILE" = 'C:/Test Workspace/isolated home' ] &&
        [ "$ZHUYE_HOME" = "$USERPROFILE/.zhuye" ] &&
        [ "$APPDATA" = "$USERPROFILE/AppData/Roaming" ] &&
        [ "$LOCALAPPDATA" = "$USERPROFILE/AppData/Local" ] &&
        [ "$WEBVIEW2_USER_DATA_FOLDER" = "$LOCALAPPDATA/WebView2" ] &&
        [ "$TEMP" = "$USERPROFILE/tmp" ] && [ "$TMP" = "$TEMP" ] &&
        [ -d "$ISO_HOME/AppData/Roaming" ] &&
        [ -d "$ISO_HOME/AppData/Local" ]
)

check_native_pid() (
    ps() {
        [ "$*" = '-l -p 42' ] || return 1
        printf '%s\n' 'PID PPID PGID WINPID TTY UID STIME COMMAND' '42 12 12 808 ? 1000 09:00 tauri-driver'
    }
    taskkill.exe() {
        [ "$MSYS2_ARG_CONV_EXCL" = '*' ] && [ "$MSYS_NO_PATHCONV" = 1 ] &&
            [ "$*" = '/PID 808 /T /F' ]
    }
    kill() { return 1; }
    stop_windows_process_tree 42
)

check_pid_fallback() (
    ps() { return 1; }
    taskkill.exe() { exit 1; }
    kill() { [ "$*" = '-KILL 42' ]; }
    stop_windows_process_tree 42
)

check_live_config_path() (
    cygpath() {
        [ "$1" = -au ] && [ "$2" = -- ] && [ "$3" = 'C:\Test Workspace\provider.toml' ] || return 1
        printf '%s\n' '/c/Test Workspace/provider.toml'
    }
    [ "$(windows_shell_path 'C:\Test Workspace\provider.toml')" = '/c/Test Workspace/provider.toml' ]
)

tcase "Windows 原生 HOME 数据和 WebView2 缓存隔离" check_isolation
tcase "Windows 驱动按原生 PID 清理进程树" check_native_pid
tcase "Windows 原生 PID 不可读时回退到 shell PID" check_pid_fallback
tcase "Windows 实模型配置路径支持原生盘符与空格" check_live_config_path
tfinish
