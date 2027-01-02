#!/usr/bin/env python3
"""离线校验父仓行为清单。无证据只核对登记，不执行场景或授予验证通过。"""
from __future__ import annotations

import argparse
import ast
import json
import re
import runpy
import sys
import tomllib
from collections import Counter
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = Path(__file__).with_name("agent_coverage.json")
UPSTREAM = ROOT / "zhuye-agent"
PLATFORMS = ("darwin", "linux", "windows")
ENUMS = ("Op", "EventMsg", "RolloutRecord")
SCENARIOS = ("desktop", "upstream")
RUST = ("host", "gpui", "engine")
FIXES = {"desktop": {"J01": "f9d1675a", "J03": "cfa4b7ae", "J05": "dd6a50ce", "J06": "6dd6c5a9",
                     "J07": "9b62b3c3", "J10": "662cdf5a", "J11": "49c04f7e"},
         "upstream": {"J02": "59943190", "J04": "2abab093", "J08": "6e017226", "J09": "00b2fa39"}}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique(values, label):
    counts = Counter(iter(values))
    duplicates = [key for key, count in counts.items() if count > 1]
    require(not duplicates, f"{label} 重复 {duplicates}")
    return set(counts)


def exact(label, actual, reviewed):
    found = unique(actual, label)
    expected = unique(reviewed, f"{label} 清单")
    require(found == expected, f"{label} 未分类 {sorted(found-expected)}，过期 {sorted(expected-found)}")


def text(path):
    return path.read_text(encoding="utf-8")


def read_json(path):
    def strict(pairs):
        unique((key for key, _ in pairs), f"{path.name} JSON 键")
        return dict(pairs)
    return json.loads(text(path), object_pairs_hook=strict)


def load_manifest(path=MANIFEST):
    return read_json(Path(path))


def layer_entries(data, journey_id=None):
    journeys = data["journeys"]
    if journey_id is not None and journey_id not in journeys:
        raise ValueError(f"未知旅程 {journey_id}")
    for jid, journey in journeys.items():
        if journey_id is None or journey_id == jid:
            for branch, spec in journey["branches"].items():
                for layer, cases in spec["layers"].items():
                    yield jid, branch, layer, cases


def desktop_requirements(journey_id=None, data=None):
    """供 runner 按 J 编号或全量查询 {桌面场景名: [必需业务断言 ID]}。无桌面场景返回空字典。"""
    result = {}
    for jid, _, layer, cases in layer_entries(data if data is not None else load_manifest(), journey_id):
        if layer == "desktop" and "state" not in cases:
            for name, checks in cases.items():
                require(name not in result and checks, f"{jid} 桌面场景重复或无断言 {name}")
                unique(checks, name)
                result[name] = checks
    return result


def definitions(tree):
    return {node.name: node for node in tree.body if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))}


def assignments(tree):
    for node in tree.body:
        if isinstance(node, (ast.Assign, ast.AnnAssign)):
            for target in node.targets if isinstance(node, ast.Assign) else [node.target]:
                if isinstance(target, ast.Name):
                    yield target.id, node.value


def check_names(fn):
    # 只接受检查调用的首参数。说明文字、注释、跳过和恒真条件均不能充当业务断言。
    for call in ast.walk(fn):
        if (isinstance(call, ast.Call) and ast.unparse(call.func).endswith(".checks.add")
                and len(call.args) >= 2 and not isinstance(call.args[1], ast.Constant)):
            value = call.args[0]
            if isinstance(value, ast.Constant):
                yield value.value
            elif isinstance(value, ast.JoinedStr):
                yield "".join(part.value if isinstance(part, ast.Constant) else "{*}" for part in value.values)


def scenario_registry(layer):
    """静态解析场景声明与注册分组，返回 (场景名→断言, 分组名→场景名列表)。"""
    prefix, base = ("desktop_e2e", ROOT) if layer == "desktop" else ("cli_e2e", UPSTREAM)
    live = base / "tests/live"
    folder = live / (prefix + "_scenarios")
    catalog, groups = {}, {}
    for path in sorted(folder.glob("sc_*.py")):
        tree = ast.parse(text(path))
        functions = definitions(tree)
        for key, node in assignments(tree):
            if key == "SCENARIOS":
                groups[path.stem] = [item.id for item in node.elts]
            if isinstance(node, ast.Call) and ast.unparse(node.func) == "lib.Scenario":
                fields = {arg.arg: arg.value for arg in node.keywords}
                name = ast.literal_eval(node.args[0] if node.args else fields["name"])
                runner = (node.args[2] if len(node.args) > 2 else fields["run"]).id
                ref = (path.stem, key)
                require(ref not in catalog, f"{layer} 重复场景声明 {ref}")
                catalog[ref] = (name, list(check_names(functions[runner])))
    registry = dict(assignments(ast.parse(text(folder / "__init__.py"))))

    def expand(node):
        refs = []
        if isinstance(node, ast.Attribute) and node.attr == "SCENARIOS":
            refs.extend((node.value.id, key) for key in groups[node.value.id])
        elif isinstance(node, ast.List):
            # 列表字面量：既支持 [sc.A, sc.B]，也支持 [*sc.SCENARIOS, *sc2.SCENARIOS]（多模块并组）。
            for item in node.elts:
                if isinstance(item, ast.Starred) and isinstance(item.value, ast.Attribute) \
                        and item.value.attr == "SCENARIOS":
                    refs.extend((item.value.value.id, key) for key in groups[item.value.value.id])
                else:
                    refs.append((item.value.id, item.attr))
        else:
            refs.extend((item.value.id, item.attr) for item in node.elts)
        return refs

    refs, members = [], {}
    if layer == "desktop":
        group = registry["GROUPS"]
        unique(map(ast.literal_eval, group.keys), "桌面注册分组")
        for key, node in zip(group.keys, group.values):
            group_refs = expand(node)
            members[ast.literal_eval(key)] = [catalog[ref][0] for ref in group_refs]
            refs.extend(group_refs)
    else:
        refs = expand(registry["_ALL"])
        members["_ALL"] = [catalog[ref][0] for ref in refs]
    exact(f"{layer} 注册", refs, catalog)
    names = [catalog[ref][0] for ref in refs]
    template = tomllib.loads(text(live / (prefix + ".example.toml")))["scenarios"]
    exact(f"{layer} 模板", names, template)
    return dict(catalog[ref] for ref in refs), members


def scenario_inventory(layer):
    return scenario_registry(layer)[0]


def referenced_cases(relative):
    """收集并行清单 JSON 登记的桌面场景名（同时带 file 与 case 且指向桌面场景目录）。"""
    require(isinstance(relative, str) and relative.startswith("tests/") and ".." not in Path(relative).parts,
            f"非法委派清单路径 {relative}")

    def walk(node):
        if isinstance(node, dict):
            if isinstance(node.get("file"), str) and isinstance(node.get("case"), str) \
                    and node["file"].startswith("tests/live/desktop_e2e_scenarios/"):
                yield node["case"]
            for value in node.values():
                yield from walk(value)
        elif isinstance(node, list):
            for item in node:
                yield from walk(item)

    return set(walk(read_json(ROOT / relative)))


def delegated_scenarios(data, groups=None):
    """桌面注册分组可整组委派给并行清单；核对委派场景确被清单登记后返回场景并集。"""
    spec = data["delegated"]
    require(isinstance(spec, dict) and set(spec) <= {"desktop"},
            f"委派清单层无效 {sorted(set(spec) - {'desktop'})}")
    mapping = spec.get("desktop", {})
    require(isinstance(mapping, dict), "桌面委派清单无效")
    registry = groups.get("desktop", {}) if groups is not None else scenario_registry("desktop")[1]
    owned = set()
    for group, relative in mapping.items():
        require(group in registry, f"委派分组不存在 {group}")
        names = set(registry[group])
        missing = sorted(names - referenced_cases(relative))
        require(not missing, f"委派分组 {group} 未在 {relative} 登记 {missing}")
        overlap = sorted(names & owned)
        require(not overlap, f"委派场景重复归属 {overlap}")
        owned |= names
    return owned


def rust_enum(source, name, parser):
    masked = parser["mask_rust"](source)
    match = re.search(rf"\bpub\s+enum\s+{name}\s*\{{", masked)
    require(match, f"枚举不存在 {name}")
    start = match.end()
    end = masked.index("\n}", start)
    for item in parser["split_top_level"](masked[start:end], source[start:end]):
        attrs, body, _ = parser["strip_attrs_and_comments"](parser["mask_rust"](item), item)
        head = re.match(r"\s*(\w+)", body)
        if head:
            rust = head[1]
            yield rust if name == "NavRoute" else (parser["serde_value"](attrs, "rename")
                                                   or parser["serde_snake_case"](rust))


def source_inventory(parser):
    # 只复用上游纯解析函数。原始枚举逐项查重后，才同快照及桌面线格式样本比较。
    protocol = UPSTREAM / "crates/protocol/protocol/src"
    snapshot = read_json(UPSTREAM / "tests/contracts/protocol_shape.json")["enums"]
    found = {}
    for enum, path in zip(ENUMS, ("op.rs", "event_msg/mod.rs", "recorder.rs")):
        found[enum] = list(rust_enum(text(protocol / path), enum, parser))
        exact(enum, found[enum], snapshot[enum]["variants"])
        if enum != "RolloutRecord":
            key = "ops" if enum == "Op" else "events"
            samples = read_json(ROOT / f"tests/contracts/{key}.json")[key]
            exact(key, found[enum], samples)
            for name, entry in samples.items():
                require(entry.get("type") == name, f"{key} 样本 type 不一致 {name}")
    services = ROOT / "crates/desktop-host/src/services"
    found["services"] = re.findall(r"\bpub\s+mod\s+(\w+)\s*;", parser["mask_rust"](text(services / "mod.rs")))
    for service in found["services"]:
        require((services / f"{service}.rs").is_file() or (services / service / "mod.rs").is_file(),
                f"服务模块不存在 {service}")
    found["routes"] = list(rust_enum(text(ROOT / "crates/gpui/src/ui/nav.rs"), "NavRoute", parser))
    found["windows"] = [line.strip() for line in text(ROOT / "tests/e2e/scenario-names.txt").splitlines() if line.strip()]
    live = re.search(r"scenarios=\((live-[^)]+)\)", text(ROOT / "tests/e2e/scenario-runner.sh"))
    found["live_windows"] = live[1].split() if live else []
    return found


def functional_tests():
    base = UPSTREAM / "tests/functional"
    result = {}
    for path in sorted(base.rglob("test_*.py")):
        tree = ast.parse(text(path))
        # 含直接断言的模块级辅助函数：仅调用它们的测试以此为断言入口。
        asserts_by_function = {fn.name for fn in tree.body if isinstance(fn, (ast.FunctionDef, ast.AsyncFunctionDef))
                               and fn.name.startswith("_") and any(isinstance(item, ast.Assert)
                                                                     for item in ast.walk(fn))}
        for node in tree.body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name.startswith("test_"):
                name = f"{path.relative_to(base).as_posix()}::{node.name}"
                require(name not in result, f"重复 functional 测试 {name}")
                # 直接 assert 或 pytest.raises 上下文均为可执行断言；恒真 assert 排除。
                asserts = [ast.unparse(item.test) for item in ast.walk(node)
                           if isinstance(item, ast.Assert) and not isinstance(item.test, ast.Constant)]
                raises = [f"pytest.raises({ast.unparse(item.args[0])})" for item in ast.walk(node)
                          if isinstance(item, ast.Call) and ast.unparse(item.func).endswith("pytest.raises")]
                # 以 assert 结尾的辅助函数调用（如 _run_ladder / _load_skill）也是断言入口。
                helpers = sorted({item.func.id for item in ast.walk(node) if isinstance(item, ast.Call)
                                  and isinstance(item.func, ast.Name) and item.func.id in asserts_by_function})
                result[name] = asserts + raises + [f"helper:{helper}" for helper in helpers]
    return result


def rust_tests(relative, parser):
    # 掩掉注释与字符串后，限定测试属性和所属函数体，防止辅助函数或注释冒充测试。
    require(relative.startswith(("crates/", "zhuye-agent/crates/")) and relative.endswith(".rs")
            and ".." not in Path(relative).parts, f"非法测试路径 {relative}")
    masked = parser["mask_rust"](text(ROOT / relative))
    pattern = re.compile(r"(?P<attrs>(?:#\s*\[[^\]]+\]\s*)+)(?:pub\s+)?(?:async\s+)?fn\s+(\w+)\s*\([^;{]*\{")
    tests = {}
    for match in pattern.finditer(masked):
        attrs, name = match.groups()
        if not re.search(r"#\s*\[\s*(?:\w+::)*test\s*[(\]]", attrs) or re.search(r"\[\s*ignore\b", attrs):
            continue
        depth = 1
        for brace in re.finditer(r"[{}]", masked[match.end():]):
            depth += 1 if brace[0] == "{" else -1
            if not depth:
                break
        require(not depth, f"测试体未闭合 {relative}::{name}")
        body = masked[match.end():match.end() + brace.start()]
        require(name not in tests, f"重复测试 {relative}::{name}")
        tests[name] = [f"{macro}#{index}" for index, macro in enumerate(re.findall(
            r"\b(assert(?:_\w+)?!)\s*\((?!\s*true\s*[,\)])", body), 1)]
    return tests


def eval_tests():
    base = UPSTREAM / "tests/eval"
    cases = read_json(base / "cases.json")
    unique((case["name"] for case in cases), "eval")
    verify = definitions(ast.parse(text(base / "run.py")))["verify"]
    literals = [node.value for node in ast.walk(verify) if isinstance(node, ast.Constant)]
    result = {}
    for case in cases:
        kind = case["kind"]
        require(("status.json" if kind == "resume" else kind) in literals, f"eval 未校验产物 {kind}")
        result[case["name"]] = [f"verify:{kind}"]
    return result


def registered_tasks():
    tree = ast.parse(text(ROOT / "tests/test_registry.py"))
    registries = [node for key, node in assignments(tree) if key == "TASKS"]
    registries.extend(call.args[0] for call in ast.walk(tree) if isinstance(call, ast.Call)
                      and ast.unparse(call.func) == "TASKS.update" and call.args)
    return unique((ast.literal_eval(key) for node in registries for key in node.keys), "任务注册表")


def discover(data):
    parser = runpy.run_path(str(UPSTREAM / "scripts/checks/protocol_shape.py"))
    inventory = source_inventory(parser)
    registries = {layer: scenario_registry(layer) for layer in SCENARIOS}
    cases = {layer: registries[layer][0] for layer in SCENARIOS}
    cases.update(functional=functional_tests(), eval=eval_tests())
    for layer in RUST:
        cases[layer] = {}
    for path in data["rust_files"]:
        layer = "engine" if path.startswith("zhuye-agent/") else "gpui" if path.startswith("crates/gpui/") else "host"
        for name, ids in rust_tests(path, parser).items():
            cases[layer][f"{path}::{name}"] = ids
    window_script = text(ROOT / "tests/e2e/run.sh")
    mac_script = text(ROOT / "tests/e2e/macos_window_smoke.sh")
    cases["window"] = {name: ["kill -0"] for name in inventory["windows"]
                       if name in mac_script and all('kill -0 "$APP_PID"' in src for src in (mac_script, window_script))}
    return inventory, cases, registered_tasks(), {layer: registries[layer][1] for layer in SCENARIOS}


def wildcard_regex(pattern):
    return re.compile(".*".join(re.escape(part) for part in pattern.split("{*}")), re.S)


def names_match(reviewed, actual):
    if reviewed == actual:
        return True
    if "{*}" in reviewed:
        return wildcard_regex(reviewed).fullmatch(actual) is not None
    if "{*}" in actual:
        return wildcard_regex(actual).fullmatch(reviewed) is not None
    return False


JOURNEY_FIELDS = ("name", "owner", "source", "start", "result", "fix", "trigger_paths",
                  "task_ids", "branches", "inventory")
STATE_KINDS = ("gap", "restricted", "manual")


def validate_manifest(data, today=None, discovered=None, verified=None):
    """核对清单与源码事实。发现漂移直接报错，不执行任何场景。

    `verified` 是本批次已判定通过的真实观测键（`(层, 场景名)`），
    只用于计算组合命中；缺省为空，组合一律记为缺口。
    """
    discovered = discovered or discover(data)
    inventory, cases, tasks = discovered[:3]
    groups = discovered[3] if len(discovered) > 3 else {}
    today = today or date.today()
    for name in ("tasks", "control_tasks", "journeys", "baseline", "delegated", "rust_files",
                 "functional_files", "combinations"):
        require(name in data, f"清单缺少 {name}")
    delegated = {"desktop": delegated_scenarios(data, groups)}
    require(isinstance(data["tasks"], dict) and data["tasks"], "层任务映射为空")
    layer_tasks = set(data["tasks"].values())
    require(not layer_tasks - tasks, f"层任务未注册 {sorted(layer_tasks - tasks)}")
    require(not set(data["control_tasks"]) - tasks, f"控制任务未注册 {sorted(set(data['control_tasks']) - tasks)}")
    accepted = set(inventory)
    declared = {kind: Counter() for kind in accepted}
    assigned = {layer: {} for layer in cases}
    states = []
    journeys = data["journeys"]
    require(isinstance(journeys, dict) and journeys, "旅程为空")
    for jid, journey in journeys.items():
        require(re.fullmatch(r"J\d{2}", jid), f"非法旅程编号 {jid}")
        for field in JOURNEY_FIELDS:
            require(field in journey, f"{jid} 缺少 {field}")
        require(journey["owner"] in ("desktop", "upstream"), f"{jid} 负责人无效")
        fix = journey["fix"]
        # P0 旅程关联近期修复提交；P1 旅程允许显式 null，表示尚无修复线索。
        require(fix is None or (isinstance(fix, dict) and fix.get("repository") in ("desktop", "upstream")
                and re.fullmatch(r"[0-9a-f]{7,40}", str(fix.get("commit", "")))), f"{jid} 修复引用无效")
        require(isinstance(journey["trigger_paths"], list) and journey["trigger_paths"]
                and all(isinstance(p, str) and p.strip() for p in journey["trigger_paths"]),
                f"{jid} 触发路径为空")
        unique(journey["task_ids"], f"{jid} task_ids")
        require(set(journey["task_ids"]) <= tasks, f"{jid} 任务未注册 {sorted(set(journey['task_ids']) - tasks)}")
        require(isinstance(journey["branches"], dict) and journey["branches"], f"{jid} 分支为空")
        for kind, items in journey["inventory"].items():
            require(kind in accepted, f"{jid} 未知清点来源 {kind}")
            require(isinstance(items, list) and items, f"{jid} {kind} 清点为空")
            unique(items, f"{jid} {kind}")
            for item in items:
                require(item in set(inventory[kind]), f"{jid} {kind} 不存在 {item}")
                declared[kind][item] += 1
        for bname, branch in journey["branches"].items():
            require(isinstance(branch, dict) and isinstance(branch.get("risk"), str)
                    and branch["risk"].strip(), f"{jid}/{bname} 缺少风险")
            layers = branch.get("layers")
            require(isinstance(layers, dict) and layers, f"{jid}/{bname} 层为空")
            for layer, content in layers.items():
                require(layer in data["tasks"], f"{jid}/{bname} 未声明层任务 {layer}")
                require(isinstance(content, dict) and content, f"{jid}/{bname}/{layer} 为空")
                if "state" in content:
                    require(set(content) == {"state", "reason", "expires"}, f"{jid}/{bname}/{layer} 缺口字段无效")
                    require(content["state"] in STATE_KINDS, f"{jid}/{bname}/{layer} 状态无效")
                    require(isinstance(content["reason"], str) and content["reason"].strip(),
                            f"{jid}/{bname}/{layer} 缺少原因")
                    expires = date.fromisoformat(content["expires"])
                    require(expires >= today, f"缺口过期 {jid}/{bname}/{layer} {expires}")
                    states.append((jid, bname, layer, content["state"]))
                    continue
                require(layer in cases, f"{jid}/{bname}/{layer} 非可验证层需登记缺口")
                for case, checks in content.items():
                    require(case in cases[layer], f"{layer} 用例不存在 {case}")
                    require(case not in delegated.get(layer, ()), f"委派场景仍被旅程映射 {case}")
                    require(isinstance(checks, list) and checks, f"{case} 缺少必需断言")
                    unique(checks, f"{case} 断言")
                    actual = cases[layer][case]
                    require(actual, f"{case} 没有可执行断言")
                    missing = [c for c in checks if not any(names_match(c, a) for a in actual)]
                    require(not missing, f"{case} 断言不存在 {missing[:3]}")
                    require(case not in assigned[layer], f"{layer} 用例重复归属 {case}")
                    assigned[layer][case] = jid
    for kind in accepted:
        found = set(inventory[kind])
        require(set(declared[kind]) == found,
                f"{kind} 未分类 {sorted(found - set(declared[kind]))}，不存在 {sorted(set(declared[kind]) - found)}")
    for layer in SCENARIOS:
        base = data["baseline"].get(layer)
        require(isinstance(base, list) and base, f"缺少 {layer} 基线")
        unique(base, f"{layer} 基线")
        found = set(cases[layer])
        handed = delegated.get(layer, set())
        require(not (set(base) & handed), f"{layer} 基线场景已委派 {sorted(set(base) & handed)}")
        owned = found - handed
        require(set(base) <= owned, f"{layer} 基线场景不存在 {sorted(set(base) - owned)}")
        # 基线是具名集合：每个基线场景必须仍存在并归属到某个旅程分支。
        require(set(base) <= set(assigned[layer]), f"{layer} 基线场景未映射 {sorted(set(base) - set(assigned[layer]))}")
        # 现存的每个自有场景都必须映射到旅程；委派分组归并行清单负责，不算未分类。
        extra = owned - set(assigned[layer])
        require(not extra, f"{layer} 新增未分类 {sorted(extra)}")
        # 基线之外的映射场景必须是经审查的新增：登记在 new_since_baseline 以便集合差可追溯。
        added = set(assigned[layer]) - set(base)
        recorded = set(data.get("new_since_baseline", {}).get(layer, []))
        require(added == recorded, f"{layer} 新增场景未登记迁移 {sorted(added - recorded)}，"
                                   f"登记但不存在 {sorted(recorded - added)}")
    for path, refs in data["rust_files"].items():
        require((ROOT / path).is_file(), f"Rust 文件不存在 {path}")
        layer = "engine" if path.startswith("zhuye-agent/") else "gpui" if path.startswith("crates/gpui/") else "host"
        require(isinstance(refs, dict) and refs, f"{path} 未登记旅程")
        for jid, names in refs.items():
            require(jid in journeys, f"{path} 引用未知旅程 {jid}")
            require(isinstance(names, list) and names, f"{path} 测试列表为空")
            unique(names, f"{path} {jid}")
            for name in names:
                key = f"{path}::{name}"
                require(key in cases[layer], f"Rust 测试不存在 {key}")
                require(cases[layer][key], f"Rust 测试无断言 {key}")
    functional_root = UPSTREAM / "tests/functional"
    for rel, refs in data["functional_files"].items():
        require((functional_root / rel).is_file(), f"functional 文件不存在 {rel}")
        require(isinstance(refs, dict) and refs, f"{rel} 未登记旅程")
        for jid, names in refs.items():
            require(jid in journeys, f"{rel} 引用未知旅程 {jid}")
            require(isinstance(names, list) and names, f"{rel} 测试列表为空")
            unique(names, f"{rel} {jid}")
            for name in names:
                key = f"{rel}::{name}"
                require(key in cases["functional"], f"functional 测试不存在 {key}")
                require(cases["functional"][key], f"functional 测试无断言 {key}")
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import agent_combinations as combos
    bindings = {(layer, name): jid for layer, items in assigned.items() for name, jid in items.items()}
    plan = combos.summarize(data["combinations"], bindings, set(verified or ()), 0)
    return dict(inventory=inventory, cases=cases, tasks=tasks, assigned=assigned,
                states=states, combinations=plan, delegated=delegated)


def load_receipts(data, directory, required_map, revision, gitlink):
    """只接受同一被测版本、同一批次且必要断言齐全的回执。"""
    sys.path.insert(0, str(ROOT / "tests/live"))
    import desktop_results as results
    paths = sorted(Path(directory).glob("*.json"))
    require(paths, "回执目录为空")
    delegated = delegated_scenarios(data)
    rows, run_ids = {}, set()
    for path in paths:
        receipt = json.loads(text(path))
        scenario = receipt.get("scenario")
        require(isinstance(scenario, str), f"未登记场景回执 {path.name}")
        if scenario in delegated:
            continue
        require(scenario in required_map, f"未登记场景回执 {path.name}")
        require(scenario not in rows, f"场景回执重复 {scenario}")
        require(receipt.get("revision") == revision, f"回执版本不一致 {scenario}")
        require(receipt.get("gitlink") == gitlink, f"回执引擎 gitlink 不一致 {scenario}")
        run_id = receipt.get("run_id")
        require(isinstance(run_id, str) and run_id, f"回执缺少 run_id {path.name}")
        run_ids.add(run_id)
        status = receipt.get("status")
        require(status in results.EXIT, f"回执状态无效 {scenario}")
        results.validate_result(receipt, scenario, results.EXIT[status], run_id,
                                required_map.get(scenario, []))
        rows[scenario] = receipt
    require(rows, "回执缺少本清单场景")
    require(len(run_ids) == 1, f"回执批次不一致 {sorted(run_ids)}")
    return rows, run_ids.pop()


def git_head(*args):
    import subprocess
    return subprocess.check_output(["git", "-C", str(ROOT), *args], text=True).strip()


def build_report(data, validated, receipts=None, revision=None, gitlink=None):
    cases = validated["cases"]
    layer_counts = Counter()
    journey_layers = Counter()
    for journey in data["journeys"].values():
        for branch in journey["branches"].values():
            for layer, content in branch["layers"].items():
                if "state" in content:
                    continue
                layer_counts[layer] += len(content)
                journey_layers[layer] += 1
    delegated = validated.get("delegated", {})
    registered = {layer: len(cases[layer]) for layer in sorted(cases)}
    if "desktop" in registered:
        registered["desktop"] = len(cases["desktop"]) - len(delegated.get("desktop", ()))
    report = {
        "status": "ok",
        "journeys": len(data["journeys"]),
        "branches": sum(len(j["branches"]) for j in data["journeys"].values()),
        "registered": registered,
        "delegated": {layer: len(names) for layer, names in sorted(delegated.items())},
        "mapped_cases": dict(sorted(layer_counts.items())),
        "baseline": {layer: len(data["baseline"][layer]) for layer in SCENARIOS},
        "required_desktop_assertions": sum(
            len(v) for v in desktop_requirements(data=data).values()),
        "states": dict(sorted(Counter(s[3] for s in validated["states"]).items())),
        "state_items": [{"journey": jid, "branch": branch, "layer": layer, "state": state}
                        for jid, branch, layer, state in validated["states"]],
        "combinations": {
            "legal_rows": validated["combinations"]["legal"],
            "fixed_observations": validated["combinations"]["fixed"],
            "plan_rows": len(validated["combinations"]["plan"]),
            "pair_total": validated["combinations"]["pair_total"],
            "fixed_hits": validated["combinations"]["fixed_hits"],
            "fixed_gaps": validated["combinations"]["fixed_gaps"],
            "pair_hits": validated["combinations"]["pair_hits"],
        },
    }
    if receipts is not None:
        rows, run_id = receipts
        required_map = desktop_requirements(data=data)
        counts = Counter(row["status"] for row in rows.values())
        missing = sorted(set(required_map) - set(rows))
        report["execution"] = {
            "revision": revision,
            "gitlink": gitlink,
            "run_id": run_id,
            "total": len(required_map),
            "executed": len(rows),
            "passed": counts.get("PASS", 0),
            "failed": counts.get("FAIL", 0),
            "skipped": counts.get("SKIP", 0),
            "not_run": len(missing),
            "not_run_scenarios": missing,
        }
    else:
        report["execution"] = {"executed": 0, "note": "未提供回执目录，仅登记核对"}
    return report


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default=str(MANIFEST))
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--receipts", default=None, help="桌面场景回执目录（同一批次）")
    parser.add_argument("--require-verified", action="store_true",
                        help="要求全部桌面登记场景在本批次实际通过")
    parser.add_argument("--revision", default=None, help="覆盖期望的桌面父提交")
    parser.add_argument("--gitlink", default=None, help="覆盖期望的引擎 gitlink")
    args = parser.parse_args(argv)
    try:
        data = load_manifest(args.manifest)
        receipts = None
        verified = set()
        revision = gitlink = None
        if args.receipts:
            revision = args.revision or git_head("rev-parse", "HEAD")
            gitlink = args.gitlink or git_head("rev-parse", "HEAD:zhuye-agent")
            receipts = load_receipts(data, args.receipts, desktop_requirements(data=data),
                                    revision, gitlink)
            # 组合命中只认本批次真实通过的桌面回执；其余观测（如 Rust 层）保持缺口。
            verified = {("desktop", name) for name, row in receipts[0].items()
                        if row.get("status") == "PASS"}
        validated = validate_manifest(data, verified=verified)
        report = build_report(data, validated, receipts, revision, gitlink) if receipts \
            else build_report(data, validated)
        if args.require_verified:
            execution = report["execution"]
            if execution.get("run_id") is None:
                raise ValueError("未提供回执目录，不能声明已验证")
            if execution["failed"] or execution["skipped"] or execution["not_run"]:
                raise ValueError(f"批次未覆盖全部桌面场景: {execution}")
        if args.json:
            print(json.dumps(report, ensure_ascii=False, indent=2))
        else:
            print(f"旅程 {report['journeys']} · 分支 {report['branches']} · "
                  f"登记场景 桌面 {report['registered']['desktop']} / 上游 {report['registered']['upstream']} · "
                  f"桌面必需断言 {report['required_desktop_assertions']}")
            print("分层登记: " + " ".join(f"{k}={v}" for k, v in report["mapped_cases"].items()))
            print("缺口/人工: " + (", ".join(f"{k}={v}" for k, v in report["states"].items()) or "无"))
            c = report["combinations"]
            print(f"组合: 合法 {c['legal_rows']} 行 · 固定 {len(c['fixed_observations'])} 项 · "
                  f"计划 {c['plan_rows']} 行 · 可达对 {c['pair_total']} · "
                  f"命中固定 {len(c['fixed_hits'])} 项 · 命中值对 {c['pair_hits']}")
            e = report["execution"]
            if e.get("run_id"):
                print(f"执行: 批次 {e['run_id'][:12]} · 实跑 {e['executed']}/{e['total']} · "
                      f"通过 {e['passed']} 失败 {e['failed']} 跳过 {e['skipped']} 未运行 {e['not_run']}")
            else:
                print("执行: 未提供回执，仅核对登记")
        return 0
    except (ValueError, OSError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print(f"覆盖清单校验失败:{exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
