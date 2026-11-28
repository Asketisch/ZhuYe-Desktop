# 每场景隔离引擎配置与 WebView 文件；在 make_isolated_env 成功后调用。
configure_window_environment() {
    local platform="$1"
    export ZHUYE_HOME="$ISO_HOME/.zhuye"
    export TMPDIR="$ISO_HOME/tmp"
    mkdir -m 700 "$TMPDIR" || return 1
    unset ZHUYE_MAIN_MODEL ZHUYE_COMPACT_MODEL ZHUYE_SUBAGENT_MODEL

    if [ "$platform" = Linux ]; then
        export XDG_DATA_HOME="$ISO_HOME/.local/share"
        export XDG_CONFIG_HOME="$ISO_HOME/.config"
        export XDG_CACHE_HOME="$ISO_HOME/.cache"
        export XDG_STATE_HOME="$ISO_HOME/.local/state"
        export XDG_RUNTIME_DIR="$ISO_HOME/.run"
        unset XDG_CONFIG_DIRS XDG_DATA_DIRS
        mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" ||
            return 1
        mkdir -m 700 "$XDG_RUNTIME_DIR" || return 1
    fi

    if [ "${E2E_LIVE_MODE:-0}" != 1 ]; then
        # 避免代理绕过回环端点或带入用户环境中的登录信息。
        unset http_proxy https_proxy all_proxy no_proxy HTTP_PROXY HTTPS_PROXY ALL_PROXY
        export NO_PROXY='*'
        export ZHUYE_MODELS_DEV_REFRESH=0
    fi
}
