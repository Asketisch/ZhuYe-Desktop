#!/usr/bin/env python3
"""同版跨端比对的归一化、独立判定与反例自测。"""
from __future__ import annotations

import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import agent_parity as parity


WORK = "/tmp/work"
WS = WORK + "/ws"


def tool_events(seq, text, *, status="success"):
    events = []
    for name, ok in seq:
        events.append({"id": "sub-1", "msg": {"type": "tool_call_begin", "call_id": name, "tool_name": name}})
        events.append({"id": "sub-1", "msg": {"type": "tool_call_end", "call_id": name, "is_error": not ok}})
    events.append({"id": "sub-1", "msg": {"type": "agent_message_delta", "delta": text}})
    events.append({"id": "sub-1", "msg": {"type": "turn_complete", "status": status}})
    return events


def request_of(messages):
    return {"messages": messages}


def j02_projection():
    prompt = "把 target.txt 改为 version=new 并读回确认，然后回复完成。"
    events = tool_events([("read", True), ("write", True), ("read", True)], "修复完成")
    requests = [
        request_of([{"role": "system", "content": "s"}, {"role": "user", "content": prompt}]),
        request_of([{"role": "system", "content": "s"}, {"role": "user", "content": prompt},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                    {"role": "tool", "content": "version=old"}]),
        request_of([{"role": "system", "content": "s"}, {"role": "user", "content": prompt},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                    {"role": "tool", "content": "version=old"},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "write"}}]},
                    {"role": "tool", "content": "ok"}]),
        request_of([{"role": "system", "content": "s"}, {"role": "user", "content": prompt},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                    {"role": "tool", "content": "version=old"},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "write"}}]},
                    {"role": "tool", "content": "ok"},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                    {"role": "tool", "content": "version=new"}]),
    ]
    rollout = [
        {"type": "session_meta"},
        {"type": "message", "role": "user", "turn_id": "t1", "content": [{"type": "text"}]},
        {"type": "message", "role": "assistant", "turn_id": "t1", "content": [{"type": "text"}]},
        {"type": "input_disposition", "reason": "turn_complete"},
    ]
    return parity.build_projection("J02", events=events, requests=requests, rollout=rollout,
                                   files={"target.txt": "version=new\n"}, ws=WS, work=WORK,
                                   approvals=[])


def j03_projection():
    events = tool_events([("write", False)], "已按拒绝处理")
    events.insert(0, {"id": "sub-1", "msg": {"type": "approval_request", "request_id": "r1",
                                             "kind": {"type": "tool", "tool_name": "write"}}})
    requests = [
        request_of([{"role": "user", "content": "尝试写入 denied.txt。"}]),
        request_of([{"role": "user", "content": "尝试写入 denied.txt。"},
                    {"role": "assistant", "tool_calls": [{"function": {"name": "write"}}]},
                    {"role": "tool", "content": "用户拒绝更改"}]),
    ]
    return parity.build_projection("J03", events=events, requests=requests, rollout=[],
                                   files={}, ws=WS, work=WORK,
                                   approvals=[{"tool": "write", "decision": "deny"}])


def j09_projection():
    events = tool_events([], "stored CHECK-653") + tool_events([], "NEW-442")
    requests = [
        request_of([{"role": "user", "content": "remember OLD-741"}]),
        request_of([{"role": "user", "content": "remember OLD-741"},
                    {"role": "assistant", "content": "stored CHECK-653"},
                    {"role": "user", "content": "recall the code"}]),
    ]
    rollout = [
        {"type": "message", "role": "user", "turn_id": "t1", "content": [{"type": "text"}]},
        {"type": "message", "role": "assistant", "turn_id": "t1", "content": [{"type": "text"}]},
        {"type": "input_disposition"},
        {"type": "message", "role": "user", "turn_id": "t2", "content": [{"type": "text"}]},
        {"type": "message", "role": "assistant", "turn_id": "t2", "content": [{"type": "text"}]},
        {"type": "input_disposition"},
    ]
    return parity.build_projection("J09", events=events, requests=requests, rollout=rollout,
                                   files={}, ws=WS, work=WORK, approvals=[])


def side(projection, passed=True):
    return {"journey": projection["journey"], "side": "serve", "verdict": "pass" if passed else "divergence",
            "passed": passed, "failures": [] if passed else ["坏"], "projection": projection, "evidence": {}}


class OracleTest(unittest.TestCase):
    def test_three_journeys_pass_and_mask_volatile_values(self):
        self.assertEqual(parity.evaluate_oracle("J02", j02_projection()), [])
        self.assertEqual(parity.evaluate_oracle("J03", j03_projection()), [])
        self.assertEqual(parity.evaluate_oracle("J09", j09_projection()), [])

    def test_normalize_masks_uuid_reminder_and_paths(self):
        text = ("/tmp/work/ws/a 19f2a7c8-1d2e-4f3a-9b1c-2d3e4f5a6b7c "
                "<system-reminder>今天</system-reminder>")
        got = parity.normalize_text(text, WS, WORK)
        self.assertIn("<WS>/a", got)
        self.assertIn("<UUID>", got)
        self.assertIn("<REMINDER>", got)

    def test_missing_terminal_or_tool_end_fails_independent_oracle(self):
        projection = j02_projection()
        projection["tools"][0]["is_error"] = None
        failures = parity.evaluate_oracle("J02", projection)
        self.assertTrue(any("工具序列" in item for item in failures))
        projection = j02_projection()
        projection["turns"] = []
        failures = parity.evaluate_oracle("J02", projection)
        self.assertTrue(any("终态" in item for item in failures))

    def test_deny_with_side_effect_or_missing_history_fails(self):
        projection = j03_projection()
        projection["files"] = {"denied.txt": "should-not-exist\n"}
        self.assertTrue(any("副作用" in item for item in parity.evaluate_oracle("J03", projection)))
        projection = j09_projection()
        projection["requests"][1]["users"] = ["recall the code", "remember OLD-741"]
        self.assertTrue(any("按序历史" in item for item in parity.evaluate_oracle("J09", projection)))

    def test_unknown_journey_is_failure(self):
        self.assertTrue(parity.evaluate_oracle("J99", j02_projection()))


class CompareTest(unittest.TestCase):
    def test_equal_passing_sides_pass(self):
        self.assertEqual(parity.compare_sides(side(j02_projection()), side(j02_projection())), [])
        self.assertEqual(parity.journey_verdict(side(j02_projection()), side(j02_projection()), []), "pass")

    def test_first_difference_locates_nested_action(self):
        base, mutated = j02_projection(), j02_projection()
        mutated["requests"][1]["users"] = ["篡改"]
        divergences = parity.compare_sides(side(base), side(mutated))
        self.assertTrue(divergences)
        self.assertIn("projection.requests[1].users", divergences[0])

    def test_both_sides_same_wrong_still_fails(self):
        broken = j02_projection()
        broken["turns"][0]["status"] = "max_iterations"
        failures = parity.evaluate_oracle("J02", broken)
        self.assertTrue(failures)
        divergences = parity.compare_sides(side(broken, passed=not failures),
                                           side(broken, passed=not failures))
        self.assertEqual(len(divergences), 2)
        self.assertIn("serve 独立判定失败", divergences[0])
        self.assertIn("desktop 独立判定失败", divergences[1])

    def test_serve_only_close_event_ignored(self):
        events = tool_events([("read", True), ("write", True), ("read", True)], "修复完成")
        events.append({"id": "sub-1", "msg": {"type": "submission_closed"}})
        original = j02_projection()
        extra = parity.build_projection("J02", events=events, requests=[
            {"messages": m["messages"]} for m in [
                {"messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "把 target.txt 改为 version=new 并读回确认，然后回复完成。"}]},
                {"messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "把 target.txt 改为 version=new 并读回确认，然后回复完成。"},
                              {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                              {"role": "tool", "content": "version=old"}]},
                {"messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "把 target.txt 改为 version=new 并读回确认，然后回复完成。"},
                              {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                              {"role": "tool", "content": "version=old"},
                              {"role": "assistant", "tool_calls": [{"function": {"name": "write"}}]},
                              {"role": "tool", "content": "ok"}]},
                {"messages": [{"role": "system", "content": "s"}, {"role": "user", "content": "把 target.txt 改为 version=new 并读回确认，然后回复完成。"},
                              {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                              {"role": "tool", "content": "version=old"},
                              {"role": "assistant", "tool_calls": [{"function": {"name": "write"}}]},
                              {"role": "tool", "content": "ok"},
                              {"role": "assistant", "tool_calls": [{"function": {"name": "read"}}]},
                              {"role": "tool", "content": "version=new"}]},
            ]
        ], rollout=[
            {"type": "session_meta"},
            {"type": "message", "role": "user", "turn_id": "t1", "content": [{"type": "text"}]},
            {"type": "message", "role": "assistant", "turn_id": "t1", "content": [{"type": "text"}]},
            {"type": "input_disposition", "reason": "turn_complete"},
        ], files={"target.txt": "version=new\n"}, ws=WS, work=WORK, approvals=[])
        self.assertEqual(parity.first_difference(original, extra), None)

    def test_identity_mismatch_blocks(self):
        manifest = {"identity": {"revision": "a" * 40, "gitlink": "b" * 40},
                    "binaries": {"desktop_ipc_bridge": {"sha256": "x"}}}
        self.assertEqual(parity.check_material_identity(manifest, "a" * 40, "b" * 40), [])
        self.assertTrue(parity.check_material_identity(manifest, "c" * 40, "b" * 40))
        self.assertTrue(parity.check_material_identity(manifest, "a" * 40, "d" * 40))
        self.assertTrue(parity.check_material_identity({"identity": manifest["identity"]}, "a" * 40, "b" * 40))

    def test_infra_precedence(self):
        bad = {"verdict": "infra_error", "passed": False, "failures": ["x"], "projection": {}}
        self.assertEqual(parity.journey_verdict(bad, side(j02_projection()), ["d"]), "infra_error")


if __name__ == "__main__":
    unittest.main()
