#!/usr/bin/env bash
# 校验 e2e 网关场景暂存的上游插件目录在「无兄弟插件仓、无 ZHUYE_PLUGINS_DIR」的
# 裸检出（CI 布局）下仍可解析。上游自 c3972f9 起把样例插件夹具收进 submodule 的
# tests/fixtures/plugins/；解析器若只认旧 zhuye-agent/plugins/，本机会因存在
# ../ZhuYe-Plugins 而假绿，CI 上 skills_and_plugins 场景才抛 FileNotFoundError。
set -u

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
unset ZHUYE_PLUGINS_DIR
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
RESULT_DIR="$TMP/results"

check_bare_checkout() {
    python3 - "$ROOT" "$TMP" <<'PY'
import os
import sys

root, isolated = sys.argv[1], sys.argv[2]
sys.path.insert(0, os.path.join(root, "tests", "live"))
import desktop_e2e_lib as lib

# 模拟 CI 裸检出：仓库父目录下没有 ZhuYe-Plugins 兄弟仓。
lib.REPO_ROOT = os.path.join(isolated, "ZhuYe-Desktop")
resolved = lib._resolve_repo_plugin_dir("plugin-demo")
expected = os.path.realpath(
    os.path.join(root, "zhuye-agent", "tests", "fixtures", "plugins", "plugin-demo")
)
assert os.path.realpath(resolved) == expected, f"解析到 {resolved}，期望 {expected}"
# skills_and_plugins 场景依赖的 WASM 工具 / Hook / 斜杠命令 / Skill / Agent 随夹具入库。
for rel in (
    "plugin.toml",
    "bin/zhuye-demo-tool.wasm",
    "bin/zhuye-demo-hook.wasm",
    "commands/hello.md",
    "hooks/hooks.json",
    "skills/demo-skill/SKILL.md",
    "agents/reviewer.md",
):
    assert os.path.isfile(os.path.join(resolved, rel)), f"夹具缺少 {rel}"
try:
    lib._resolve_repo_plugin_dir("no-such-plugin")
except FileNotFoundError:
    pass
else:
    raise AssertionError("不存在的插件目录必须抛 FileNotFoundError")
print("plugin-demo → zhuye-agent/tests/fixtures/plugins/plugin-demo")
PY
}

check_override() {
    local override="$TMP/override"
    mkdir -p "$override/plugins/custom" || return 1
    printf '# override\n' > "$override/plugins/custom/plugin.toml"
    python3 - "$ROOT" "$override" <<'PY'
import os
import sys

root, override = sys.argv[1], sys.argv[2]
sys.path.insert(0, os.path.join(root, "tests", "live"))
os.environ["ZHUYE_PLUGINS_DIR"] = override
import desktop_e2e_lib as lib

resolved = lib._resolve_repo_plugin_dir("custom")
assert os.path.realpath(resolved) == os.path.realpath(
    os.path.join(override, "plugins", "custom")
), resolved
print("ZHUYE_PLUGINS_DIR 覆盖优先于仓库内夹具")
PY
}

suite_begin "e2e-plugin-fixture"
tcase "裸检出下 plugin-demo 经 submodule 夹具路径解析" check_bare_checkout
tcase "ZHUYE_PLUGINS_DIR 显式覆盖优先" check_override
tfinish
