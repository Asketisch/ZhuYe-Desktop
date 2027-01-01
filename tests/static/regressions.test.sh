#!/usr/bin/env bash
# 自测 regressions.mjs：闭合登记通过；缺项、缺失用例、与使用清单撞车均须失败。
set -eu
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

python3 - "$HERE/regressions.mjs" "$ROOT" "$TMP/ok" <<'PY'
import json, pathlib, re, sys
checker, repo, dest = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
text = pathlib.Path(checker).read_text(encoding="utf-8")
m = re.search(r"const REQUIRED_DEFECT_IDS = \[([\s\S]*?)\];", text)
if not m:
    raise SystemExit("missing REQUIRED_DEFECT_IDS")
ids = re.findall(r"'([^']+)'", m.group(1))

dest.mkdir(parents=True)
(dest / "tests/live").mkdir(parents=True)
(dest / "tests/live/fixture_case.py").write_text(
    'lib.Scenario(\n    "fixture_case",\n)\n',
    encoding="utf-8",
)
(dest / "tests/agent_usage.json").write_text(
    json.dumps({"items": [{"id": "session.create"}]}),
    encoding="utf-8",
)
defects = []
for iid in ids:
    defects.append({
        "id": iid,
        "symptom": "夹具症状",
        "file": "tests/live/fixture_case.py",
        "case": "fixture_case",
    })
(dest / "tests/regressions.json").write_text(
    json.dumps({"version": 1, "defects": defects}, ensure_ascii=False, indent=2),
    encoding="utf-8",
)
md = ["# fixture"] + [f"`{i}`" for i in ids]
(dest / "tests/REGRESSIONS.md").write_text("\n".join(md) + "\n", encoding="utf-8")
PY

# 1. 正例
node "$HERE/regressions.mjs" --root "$TMP/ok" >/dev/null

# 2. 负例：登记缺项
cp -a "$TMP/ok" "$TMP/missing"
python3 - "$TMP/missing/tests/regressions.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["defects"] = [i for i in d["defects"] if i["id"] != "reg.inflight_hot_switch"]
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/regressions.mjs" --root "$TMP/missing" >/dev/null 2>"$TMP/missing.err"; then
    echo "缺项夹具应当失败" >&2
    exit 1
fi
grep -q "缺陷回归登记 缺项: reg.inflight_hot_switch" "$TMP/missing.err"

# 3. 负例：登记的用例不存在
cp -a "$TMP/ok" "$TMP/nocase"
python3 - "$TMP/nocase/tests/regressions.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["defects"][0]["case"] = "missing_case_name"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/regressions.mjs" --root "$TMP/nocase" >/dev/null 2>"$TMP/nocase.err"; then
    echo "缺失用例应当失败" >&2
    exit 1
fi
grep -q "登记的用例不存在" "$TMP/nocase.err"

# 4. 负例：登记的测试文件不存在
cp -a "$TMP/ok" "$TMP/nofile"
python3 - "$TMP/nofile/tests/regressions.json" <<'PY'
import json, sys
p = sys.argv[1]
d = json.load(open(p))
d["defects"][0]["file"] = "tests/live/missing_case.py"
json.dump(d, open(p, "w"), ensure_ascii=False)
PY
if node "$HERE/regressions.mjs" --root "$TMP/nofile" >/dev/null 2>"$TMP/nofile.err"; then
    echo "缺失测试文件应当失败" >&2
    exit 1
fi
grep -q "登记的测试文件不存在" "$TMP/nofile.err"

# 5. 负例：与使用清单编号撞车
cp -a "$TMP/ok" "$TMP/collide"
python3 - "$TMP/collide/tests/agent_usage.json" "$TMP/collide/tests/regressions.json" <<'PY'
import json, sys
usage, regs = sys.argv[1], sys.argv[2]
u = json.load(open(usage))
r = json.load(open(regs))
u["items"].append({"id": r["defects"][0]["id"]})
json.dump(u, open(usage, "w"), ensure_ascii=False)
PY
if node "$HERE/regressions.mjs" --root "$TMP/collide" >/dev/null 2>"$TMP/collide.err"; then
    echo "与使用清单撞车应当失败" >&2
    exit 1
fi
grep -q "与使用清单编号撞车" "$TMP/collide.err"

echo "regressions 自测通过"
