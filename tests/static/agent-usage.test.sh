#!/usr/bin/env bash
# 自测 agent-usage.mjs：闭合清单通过；缺项、缺失测试、仅命令调用、契约回放和未闭合 pending 均须失败。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# 从校验器抽出锁定编号，生成一份结构完整的隔离夹具。
python3 - "$HERE/agent-usage.mjs" "$ROOT" "$TMP/ok" <<'PY'
import json, pathlib, re, sys
checker, repo, dest = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
text = pathlib.Path(checker).read_text(encoding="utf-8")

def grab(name):
    m = re.search(rf"const {name} = \[([\s\S]*?)\];", text)
    if not m:
        raise SystemExit(f"missing {name}")
    return re.findall(r"'([^']+)'", m.group(1))

def grab_set(name):
    m = re.search(rf"const {name} = new Set\(\[([\s\S]*?)\]\);", text)
    if not m:
        raise SystemExit(f"missing {name}")
    return re.findall(r"'([^']+)'", m.group(1))

ids = grab("REQUIRED_ITEM_IDS")
excls = grab("REQUIRED_EXCLUSION_IDS")
op_ex = set(grab_set("REQUIRED_OP_EXCLUSIONS"))
ev_ex = set(grab_set("REQUIRED_EVENT_EXCLUSIONS"))
ops = json.loads((repo / "tests/contracts/ops.json").read_text())
events = json.loads((repo / "tests/contracts/events.json").read_text())

dest.mkdir(parents=True)
(dest / "tests/contracts").mkdir(parents=True)
(dest / "tests/contracts/ops.json").write_text(json.dumps(ops), encoding="utf-8")
(dest / "tests/contracts/events.json").write_text(json.dumps(events), encoding="utf-8")
(dest / "tests/live").mkdir(parents=True)
(dest / "tests/live/fixture_case.py").write_text(
    'lib.Scenario(\n    "fixture_case",\n)\n'
    'cx.checks.add("回合成功结束", t.completed and "MARKER" in t.final_text, "")\n'
    'needle_user_input = "app.turn zhuye_interrupt"\n',
    encoding="utf-8",
)
# 给协议针准备一份包含全部可能 needle 的夹具文本
needles = " ".join(list(ops["ops"]) + list(events["events"]) + ["app.turn", "token_counts", "zhuye_mcp_elicitation_response", "zhuye_ask_user_input_response"])
(dest / "tests/live/fixture_case.py").write_text(
    (dest / "tests/live/fixture_case.py").read_text(encoding="utf-8") + needles + "\n",
    encoding="utf-8",
)

test = {
    "file": "tests/live/fixture_case.py",
    "case": "fixture_case",
    "assertion": "behavior",
    "checks": ["回合成功结束"],
}
items = []
for iid in ids:
    items.append({
        "id": iid,
        "group": "夹具",
        "path": iid,
        "trigger": "夹具触发",
        "must_see": "回合成功结束",
        "layer": "gateway",
        "status": "covered",
        "tests": [test],
    })
protocol_ops = []
for name in ops["ops"]:
    if name in op_ex:
        protocol_ops.append({"name": name, "status": "excluded", "reason": "夹具排除"})
    else:
        protocol_ops.append({"name": name, "status": "covered", "via": "fixture", "needle": name if name != "user_input" else "app.turn", "tests": [test]})
protocol_events = []
for name in events["events"]:
    if name in ev_ex:
        protocol_events.append({"name": name, "status": "excluded", "reason": "夹具排除"})
    else:
        protocol_events.append({"name": name, "status": "covered", "via": "fixture", "needle": name, "tests": [test]})
catalog = {
    "version": 1,
    "items": items,
    "protocol": {"ops": protocol_ops, "events": protocol_events},
    "exclusions": [{"id": i, "reason": "夹具排除原因"} for i in excls],
}
(dest / "tests/agent_usage.json").write_text(json.dumps(catalog, ensure_ascii=False, indent=2), encoding="utf-8")
md = ["# fixture"] + [f"`{i}`" for i in ids + excls]
(dest / "tests/AGENT_USAGE.md").write_text("\n".join(md) + "\n", encoding="utf-8")
PY

# 1. 正例：闭合清单通过
node "$HERE/agent-usage.mjs" --root "$TMP/ok" >/dev/null

# 2. 负例：清单缺项
cp -a "$TMP/ok" "$TMP/missing"
python3 - "$TMP/missing/tests/agent_usage.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["items"] = [i for i in d["items"] if i["id"] != "session.create"]
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/agent-usage.mjs" --root "$TMP/missing" >/dev/null 2>"$TMP/missing.err"; then
    echo "缺项夹具应当失败" >&2
    exit 1
fi
grep -q "使用清单 缺项: session.create" "$TMP/missing.err"

# 3. 负例：登记的测试不存在
cp -a "$TMP/ok" "$TMP/nofile"
python3 - "$TMP/nofile/tests/agent_usage.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["items"][0]["tests"][0]["file"] = "tests/live/missing_case.py"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/agent-usage.mjs" --root "$TMP/nofile" >/dev/null 2>"$TMP/nofile.err"; then
    echo "缺失测试文件应当失败" >&2
    exit 1
fi
grep -q "登记的测试文件不存在" "$TMP/nofile.err"

# 4. 负例：只有命令被调用
cp -a "$TMP/ok" "$TMP/cmd"
cat > "$TMP/cmd/tests/live/fixture_case.py" <<'EOF'
lib.Scenario(
    "fixture_case",
)
cx.checks.add("命令受理", bool(ack), "")
EOF
python3 - "$TMP/cmd/tests/agent_usage.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
for item in d["items"]:
    item["tests"][0]["checks"] = ["命令受理"]
    item["tests"][0]["assertion"] = "command_called"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/agent-usage.mjs" --root "$TMP/cmd" >/dev/null 2>"$TMP/cmd.err"; then
    echo "仅命令调用应当失败" >&2
    exit 1
fi
grep -q "不算覆盖" "$TMP/cmd.err"

# 4b. 负例：口径写成 behavior，但检查条件只证明命令被调用
cp -a "$TMP/ok" "$TMP/weak"
cat > "$TMP/weak/tests/live/fixture_case.py" <<'EOF'
lib.Scenario(
    "fixture_case",
)
cx.checks.add("命令受理", bool(ack), "")
EOF
python3 - "$TMP/weak/tests/agent_usage.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["items"][0]["tests"][0]["checks"] = ["命令受理"]
d["items"][0]["tests"][0]["assertion"] = "behavior"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/agent-usage.mjs" --root "$TMP/weak" >/dev/null 2>"$TMP/weak.err"; then
    echo "弱行为口径应当失败" >&2
    exit 1
fi
grep -q "只有命令被调用或缺少行为结果" "$TMP/weak.err"

# 5. 负例：契约回放不能充当使用覆盖
cp -a "$TMP/ok" "$TMP/replay"
mkdir -p "$TMP/replay/crates/gpui/src/stores"
echo 'fn contract_replay() {}' > "$TMP/replay/crates/gpui/src/stores/contract_tests.rs"
python3 - "$TMP/replay/tests/agent_usage.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["items"][0]["tests"][0]["file"] = "crates/gpui/src/stores/contract_tests.rs"
d["items"][0]["tests"][0]["case"] = "contract_replay"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/agent-usage.mjs" --root "$TMP/replay" >/dev/null 2>"$TMP/replay.err"; then
    echo "契约回放应当失败" >&2
    exit 1
fi
grep -q "契约回放" "$TMP/replay.err"

# 6. 负例：pending 项使清单不闭合
cp -a "$TMP/ok" "$TMP/pending"
python3 - "$TMP/pending/tests/agent_usage.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["items"][0]["status"] = "pending"
d["items"][0]["tests"] = []
d["items"][0]["gap"] = "尚未覆盖"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/agent-usage.mjs" --root "$TMP/pending" >/dev/null 2>"$TMP/pending.err"; then
    echo "pending 清单应当失败" >&2
    exit 1
fi
grep -q "尚未闭合" "$TMP/pending.err"

echo "agent-usage 自测通过"
