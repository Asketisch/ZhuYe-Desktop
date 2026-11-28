#!/usr/bin/env bash
# 用最小控件树验证聊天会等待流式片段、终态及可操作的输入框。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$HERE/../lib.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/driver" <<'DRIVER'
#!/usr/bin/env bash
case "$2" in
    set|value-is) [ "${AX_FIXTURE:-}" != missing ] ;;
    press) exit 0 ;;
    snapshot)
        if [ -f "$AX_TMP/e2e-stream-release" ]; then
            printf '[{"AXRole":"AXStaticText","AXValue":"window first chat fragment window chat complete"},{"AXRole":"AXButton","AXTitle":"复制消息"},{"AXRole":"AXButton","AXTitle":"复制消息"}]'
        else
            printf '[{"AXTitle" : "停止"},{"AXValue":"window first chat fragment"}]'
        fi ;;
esac
DRIVER
chmod +x "$TMP/driver"
export AX_TMP="$TMP" E2E_AX_CONTROL_TRIES=1
test_case() { bash "$ROOT/tests/e2e/macos_agent_scenario.sh" "$TMP/driver" 123 "$TMP" "$TMP" chat; }
test_case
rc=0
AX_FIXTURE=missing test_case || rc=$?
[ "$rc" = 4 ]
