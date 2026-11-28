#!/usr/bin/env bash
# 真实窗口入口支持引擎配置与上游 CLI 场景配置，输出文件权限受限。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
source "$ROOT/tests/lib.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
cat > "$TMP/cli.toml" <<'TOML'
[endpoint]
base_url = "http://127.0.0.1:1234/v1"
api_key = "fixture-key"
model = "fixture-model"
endpoint = "openai"
context_window = 4096
TOML
python3 "$ROOT/tests/live/prepare_window_config.py" "$TMP/cli.toml" "$TMP/generated.toml"
python3 - "$TMP/generated.toml" <<'PY'
import os, stat, sys, tomllib
with open(sys.argv[1], 'rb') as stream:
    config = tomllib.load(stream)
assert config['active']['group'] == 'e2e'
assert config['model_group'][0]['api_key'] == 'fixture-key'
assert config['model_group'][0]['model'] == 'fixture-model'
assert config['context_windows']['entries']['fixture-model'] == 4096
assert config['hooks']['enabled'] == []
if os.name != 'nt':
    assert stat.S_IMODE(os.stat(sys.argv[1]).st_mode) == 0o600
PY
cat > "$TMP/app.toml" <<'TOML'
config_version = 2
[active]
group = "fixture"
credential = "fixture-plan"
bundled_skills = true
[[model_group]]
id = "fixture"
endpoint = "openai"
base_url = "http://127.0.0.1:4321/v1"
temperature = 0.5
responses_api = true
[[model_group.credentials]]
label = "fixture-plan"
api_key = """fixture-引号\"\u007f"""
model = "fixture-model"
[routing.main]
primary = "fixture/fixture-model"
fallbacks = ["fixture/another-model"]
[context_windows.entries]
"fixture/fixture-model" = 4096
[hooks]
enabled = ["test-hook"]
[telemetry]
dir = "/outside-isolation"
[mcp_servers.fixture]
command = "external-process"
[cache_warming]
enabled = true
TOML
python3 "$ROOT/tests/live/prepare_window_config.py" "$TMP/app.toml" "$TMP/filtered.toml"
python3 - "$TMP/app.toml" "$TMP/filtered.toml" <<'PY'
import sys, tomllib
with open(sys.argv[1], 'rb') as stream:
    original = tomllib.load(stream)
with open(sys.argv[2], 'rb') as stream:
    config = tomllib.load(stream)
assert config['active'] == {'group': 'fixture', 'credential': 'fixture-plan'}
assert config['hooks'] == {'enabled': []}
for key in ('config_version', 'model_group', 'routing', 'context_windows'):
    assert config[key] == original[key]
assert not set(config) & {'telemetry', 'mcp_servers', 'cache_warming'}
PY
printf '[endpoint\n' > "$TMP/invalid.toml"
if python3 "$ROOT/tests/live/prepare_window_config.py" "$TMP/invalid.toml" "$TMP/output.toml" 2>/dev/null; then
    echo '无效配置不能通过' >&2
    exit 1
fi
echo 'e2e-live-config.test.sh: ok'
