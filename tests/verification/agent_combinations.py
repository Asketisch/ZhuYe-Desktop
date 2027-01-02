"""离线两两组合。生成的行是测试目标，命中仅来自已核对的实际业务证据。"""
from __future__ import annotations

from itertools import combinations, product
from random import Random


def pairs(row):
    return set(combinations(sorted(row.items()), 2))


def legal_rows(config):
    factors = config["factors"]
    if len(factors) < 2:
        raise ValueError("两两组合至少需要两个维度")
    for key, values in factors.items():
        if not values or len(values) != len(set(values)):
            raise ValueError(f"组合维度为空或重复 {key}")
    for rule in config["exclude"]:
        if not rule or any(k not in factors or v not in factors[k] for k, v in rule.items()):
            raise ValueError(f"非法组合约束 {rule}")
    rows = []
    for values in product(*factors.values()):
        row = dict(zip(factors, values))
        if not any(rule.items() <= row.items() for rule in config["exclude"]):
            rows.append(row)
    if any({row[key] for row in rows} != set(values) for key, values in factors.items()):
        raise ValueError("组合约束排除了整个维度或取值")
    return rows


def generate(rows, fixed, seed):
    """先保留固定行，再按种子打散同分候选，贪心补全所有可达值对。"""
    candidates = [(row, pairs(row)) for row in rows]
    Random(seed).shuffle(candidates)
    possible = set().union(*(covered for _, covered in candidates))
    missing = possible.copy()
    result = []
    for row in fixed:
        if row not in rows:
            raise ValueError(f"固定组合不合法 {row}")
        if row not in result:
            result.append(row)
        missing.difference_update(pairs(row))
    while missing:
        row, covered = max(candidates, key=lambda item: len(item[1] & missing))
        result.append(row)
        missing.difference_update(covered)
    return possible, result


def summarize(config, bindings, verified, seed):
    """每个绑定引用一个可独立判定的场景，严禁跨场景拼出从未执行的组合。"""
    rows = legal_rows(config)
    fixed, hits, observed = {}, [], []
    for name, binding in config["observations"].items():
        key = (binding["layer"], binding["scenario"])
        if key not in bindings or bindings[key] != binding["journey"]:
            raise ValueError(f"组合引用场景或旅程错误 {name}")
        if key in observed:
            raise ValueError(f"同一场景不可冒充多种组合 {key}")
        observed.append(key)
        row = binding["values"]
        if row not in rows or type(binding["fixed"]) is not bool:
            raise ValueError(f"非法组合 {name}")
        if binding["fixed"]:
            fixed[name] = row
        if key in verified:
            hits.append(name)
    if not fixed:
        raise ValueError("缺少固定高风险组合")
    possible, plan = generate(rows, fixed.values(), seed)
    actual = [config["observations"][name]["values"] for name in hits]
    covered = set().union(*(pairs(row) for row in actual))
    return {
        "seed": seed, "legal": len(rows), "plan": plan,
        "fixed": list(fixed), "fixed_hits": sorted(set(fixed) & set(hits)),
        "fixed_gaps": sorted(set(fixed) - set(hits)), "observed": hits,
        "row_hits": [row for row in plan if row in actual],
        "row_gaps": [row for row in plan if row not in actual],
        "pair_total": len(possible), "pair_hits": len(covered),
        "pair_gaps": sorted(possible - covered),
    }
