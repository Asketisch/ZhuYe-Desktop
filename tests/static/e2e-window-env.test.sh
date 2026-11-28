#!/usr/bin/env bash
# 窗口隔离应当覆盖启动器继承的真实浏览器数据目录和模型设置。
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"
source "$HERE/../e2e/window-env.sh"
fixture="$(mktemp -d)"
trap 'cd "$ROOT"; cleanup_isolated_env; rm -rf "$fixture"' EXIT
export ZHUYE_MAIN_MODEL=external-test-model XDG_DATA_HOME="$fixture/unisolated"
export HTTP_PROXY='http://external.invalid' no_proxy='external.invalid'
export E2E_LIVE_MODE=0
make_isolated_env "$fixture"
configure_window_environment Linux
[ "$ZHUYE_HOME" = "$ISO_HOME/.zhuye" ]
for path in "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_RUNTIME_DIR" "$TMPDIR"; do
    [ -d "$path" ]
    [[ "$path" = "$ISO_HOME/"* ]]
done
[ -z "${ZHUYE_MAIN_MODEL+x}${HTTP_PROXY+x}${no_proxy+x}" ]
[ "$NO_PROXY" = '*' ] && [ "$ZHUYE_MODELS_DEV_REFRESH" = 0 ]

# 实模型显式入口仍可沿用系统代理。
(
    export TMPDIR="$fixture" E2E_LIVE_MODE=1 HTTPS_PROXY='http://explicit.invalid'
    make_isolated_env "$fixture"
    configure_window_environment Darwin
    [ "$HTTPS_PROXY" = 'http://explicit.invalid' ]
    cd "$ROOT"
    cleanup_isolated_env
)
echo 'e2e-window-env.test.sh self-test: ok'
