# 每场景隔离引擎配置与桌面数据，在 make_isolated_env 成功后调用。
configure_window_environment() {
    local platform="$1"
    local host_os="${2:-$(uname -s)}"
    export ZHUYE_HOME="$ISO_HOME/.zhuye"
    export TMPDIR="$ISO_HOME/tmp"
    # Windows Git Bash（MSYS2/MINGW）不支持 POSIX chmod 700，无论目标模拟平台为何都会报 Permission denied。
    case "${platform}:${host_os}" in
        MINGW*:*|MSYS*:*|CYGWIN*:*|*:MINGW*|*:MSYS*|*:CYGWIN*) mkdir -p "$TMPDIR" || return 1 ;;
        *) mkdir -m 700 "$TMPDIR" || return 1 ;;
    esac
    unset ZHUYE_MAIN_MODEL ZHUYE_COMPACT_MODEL ZHUYE_SUBAGENT_MODEL GEMINI_API_KEY GOOGLE_API_KEY
    export ZHUYE_NO_PATH_FIX=1 PYTHONDONTWRITEBYTECODE=1
    # 应用 tracing 走 tracing_subscriber::fmt::init(),无 RUST_LOG 时默认只记
    # ERROR —— E2E 的 e2e-*-window.log 基本为空,排障无从下手。这里给 info
    # 级默认值(调用方已显式设置则尊重);env-filter 透传给应用进程。
    export RUST_LOG="${RUST_LOG:-info,zhuye_desktop=debug,zhuye_desktop_host=debug,zhuye_gpui=debug}"

    if [ "$platform" = Linux ]; then
        export XDG_DATA_HOME="$ISO_HOME/.local/share"
        export XDG_CONFIG_HOME="$ISO_HOME/.config"
        export XDG_CACHE_HOME="$ISO_HOME/.cache"
        export XDG_STATE_HOME="$ISO_HOME/.local/state"
        export XDG_RUNTIME_DIR="$ISO_HOME/.run"
        unset XDG_CONFIG_DIRS XDG_DATA_DIRS
        mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" ||
            return 1
        case "$host_os" in
            MINGW*|MSYS*|CYGWIN*) mkdir -p "$XDG_RUNTIME_DIR" || return 1 ;;
            *) mkdir -m 700 "$XDG_RUNTIME_DIR" || return 1 ;;
        esac
    fi

    if [ "${E2E_LIVE_MODE:-0}" != 1 ]; then
        # 避免代理绕过回环端点或带入用户环境中的登录信息。
        unset http_proxy https_proxy all_proxy no_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY
        export NO_PROXY='*'
        export ZHUYE_MODELS_DEV_REFRESH=0
    fi
}
