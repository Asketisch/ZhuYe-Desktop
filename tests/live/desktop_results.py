"""逐场景回执校验。只将可审计的业务结果折叠进 lib.sh。"""
from __future__ import annotations

import json
import os
import re
import sys
from collections import Counter
from pathlib import Path

EXIT = {"PASS": 0, "SKIP": 2, "FAIL": 1}


def safe_detail(text: str) -> str:
    text = re.sub(r"(?i)(?:authorization|[\w-]*api[_-]?key|auth[_-]?token|access[_-]?token|password|secret)[\"']?\s*[:=][^\n]*", "[已脱敏]", str(text))
    text = re.sub(r"(?i)\b(?:bearer\s+|sk-)[^\s,\"']+|https?://[^\s?]+\?\S+", "[已脱敏]", text)
    return " ".join(text.split())[:600]


def verdict(items: list[dict]) -> str:
    business = [x for x in items if x["kind"] == "business"]
    if not business or any(x["status"] == "fail" for x in items):
        return "FAIL"
    if all(x["status"] == "skip" for x in business):
        return "SKIP"
    return "PASS"


class Checks:
    def __init__(self):
        self.items = []
        self._counts = Counter()

    def _record(self, name, status, detail, kind):
        self._counts[name] += 1
        count = self._counts[name]
        self.items.append({"id": name if count == 1 else f"{name}#{count}", "name": name,
                           "kind": kind, "status": status, "detail": safe_detail(detail)})

    def add(self, name: str, ok: bool, detail: str = "", *, kind="business") -> bool:
        self._record(name, "pass" if ok else "fail", detail, kind)
        return bool(ok)

    def skip(self, name: str, reason: str) -> None:
        self._record(name, "skip", reason, "business")

    @property
    def status(self):
        return verdict(self.items)


def _matches(pattern: str, name: str) -> bool:
    """必需断言可含 `{*}` 模板位（如 f-string 生成的检查名）；按模板匹配实际检查名。"""
    if pattern == name:
        return True
    if "{*}" not in pattern:
        return False
    regex = ".*".join(re.escape(part) for part in pattern.split("{*}"))
    return re.fullmatch(regex, name, re.S) is not None


def missing_required(required, passed):
    """返回未被任何已通过业务断言满足的必需断言。"""
    return [pattern for pattern in required if not any(_matches(pattern, name) for name in passed)]


def validate_result(result, scenario, rc, run_id, required=()):
    if not run_id or result.get("run_id") != run_id or result.get("scenario") != scenario:
        raise ValueError("回执与运行批次或场景不符")
    items = result.get("checks")
    if not isinstance(items, list) or not items:
        raise ValueError("缺少检查项")
    seen = set()
    passed = set()
    for item in items:
        name, key = item.get("name"), item.get("id")
        if (not all(isinstance(v, str) and v.strip() and not re.search(r"[\x00-\x1f]", v) for v in (name, key))
                or key in seen or item.get("kind") not in ("business", "fixture")
                or item.get("status") not in ("pass", "fail", "skip")):
            raise ValueError("无效或重复的检查项")
        seen.add(key)
        if item["kind"] == "business" and item["status"] == "pass":
            passed.add(name)
    status = verdict(items)
    if not any(i["kind"] == "business" for i in items):
        raise ValueError("没有业务断言")
    if status != result.get("status") or rc != EXIT[status]:
        raise ValueError("检查项、场景状态与退出码不一致")
    lost = missing_required(required, passed)
    if status == "PASS" and lost:
        raise ValueError(f"缺少必要断言 {sorted(lost)}")
    return [i for i in items if i["kind"] == "business" or i["status"] != "pass"]


def delegated_assertions(scenario: str) -> list[str] | None:
    """并行清单登记的桌面场景回执要求：使用清单的检查名优先，回归清单只登记用例时为空白名单。"""
    root = Path(__file__).resolve().parents[1]
    checks: list[str] = []

    def walk(node):
        if isinstance(node, dict):
            if (isinstance(node.get("file"), str) and isinstance(node.get("case"), str)
                    and node["file"].startswith("tests/live/desktop_e2e_scenarios/")
                    and node["case"] == scenario):
                checks.extend(item for item in node.get("checks") or [] if isinstance(item, str))
            for value in node.values():
                walk(value)
        elif isinstance(node, list):
            for item in node:
                walk(item)

    walk(json.loads((root / "agent_usage.json").read_text(encoding="utf-8")))
    if checks:
        return list(dict.fromkeys(checks))
    regressions = json.loads((root / "regressions.json").read_text(encoding="utf-8"))
    if any(defect.get("case") == scenario for defect in regressions.get("defects", [])):
        return []
    return None


def required_assertions(scenario: str, manifest_path: str | None = None) -> list[str]:
    """从行为清单读取场景必需业务断言；并行清单委派的场景按其登记裁决，均未登记时显式报错。"""
    manifest_path = manifest_path or os.environ.get("ZHUYE_E2E_REQUIRED_MANIFEST")
    if not manifest_path:
        default = Path(__file__).resolve().parents[1] / "verification" / "agent_coverage.json"
        manifest_path = str(default)
    data = json.loads(Path(manifest_path).read_text(encoding="utf-8"))
    required: dict[str, list[str]] = {}
    for journey in data.get("journeys", {}).values():
        for branch in journey.get("branches", {}).values():
            desktop = (branch.get("layers") or {}).get("desktop")
            if isinstance(desktop, dict):
                # 缺口登记(state/reason/expires)整层替代场景映射,不得混进必需断言表。
                if "state" in desktop:
                    continue
                for name, checks in desktop.items():
                    if name in required and required[name] != list(checks):
                        raise ValueError(f"清单中场景 {name} 的必需断言相互冲突")
                    required[name] = list(checks)
    if scenario not in required:
        delegated = delegated_assertions(scenario)
        if delegated is None:
            raise ValueError(f"场景 {scenario} 未登记必需断言，不能判定为通过")
        return delegated
    return required[scenario]


def main():
    path, scenario, rc, run_id, destination = sys.argv[1:]
    result = json.loads(Path(path).read_text(encoding="utf-8"))
    required = required_assertions(scenario)
    if result.get("status") == "PASS":
        validate_result(result, scenario, int(rc), run_id, required=required)
    items = validate_result(result, scenario, int(rc), run_id)
    with Path(destination).open("x", encoding="utf-8") as out:
        json.dump(result, out, ensure_ascii=False, indent=2)
    for item in items:
        print(f"{item['status'].upper()}\t{scenario} · {item['name']}\t{safe_detail(item.get('detail', ''))}")


if __name__ == "__main__":
    main()
