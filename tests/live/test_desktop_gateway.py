#!/usr/bin/env python3
"""桌面严格假网关的单元测试：校验、400、慢速流、闸门、断连与会话隔离。"""

from __future__ import annotations

import json
import os
import socket
import sys
import threading
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path

HERE = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(REPO_ROOT, "zhuye-agent", "tests", "functional"))

from desktop_gateway import DesktopScriptedGateway  # noqa: E402
from desktop_gateway_validate import validate_request  # noqa: E402


def _post(url: str, payload: dict, timeout: float = 5.0) -> tuple[int, bytes]:
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as err:
        return err.code, err.read()


def _sse_text(body: bytes) -> str:
    """拼接 OpenAI SSE 文本 delta，便于断言被拆片的回复。"""
    parts: list[str] = []
    for line in body.decode("utf-8", errors="replace").splitlines():
        if not line.startswith("data: ") or line.strip() == "data: [DONE]":
            continue
        try:
            chunk = json.loads(line[6:])
        except json.JSONDecodeError:
            continue
        for choice in chunk.get("choices") or []:
            delta = (choice or {}).get("delta") or {}
            if delta.get("content"):
                parts.append(str(delta["content"]))
    return "".join(parts)


def _legal_openai(text: str = "hello") -> dict:
    return {
        "model": "gateway-1",
        "messages": [
            {"role": "system", "content": "sys"},
            {"role": "user", "content": text},
            {
                "role": "user",
                "content": "<system-reminder>Active Tools</system-reminder>",
            },
        ],
        "tools": [{"type": "function", "function": {"name": "bash", "parameters": {}}}],
    }


class ValidateRequestTests(unittest.TestCase):
    def test_trailing_system_reminder_is_allowed(self) -> None:
        self.assertEqual(validate_request("openai", _legal_openai()), [])

    def test_illegal_tool_name_is_rejected(self) -> None:
        req = _legal_openai()
        req["tools"][0]["function"]["name"] = "bad.tool"
        reasons = validate_request("openai", req)
        self.assertTrue(any("工具名不合法" in r for r in reasons), reasons)

    def test_unpaired_tool_call_is_rejected(self) -> None:
        req = _legal_openai()
        req["messages"].insert(
            2,
            {
                "role": "assistant",
                "tool_calls": [
                    {
                        "id": "call-1",
                        "type": "function",
                        "function": {"name": "bash", "arguments": "{}"},
                    }
                ],
            },
        )
        reasons = validate_request("openai", req)
        self.assertTrue(any("缺少对应结果" in r for r in reasons), reasons)

    def test_empty_user_content_is_rejected(self) -> None:
        req = _legal_openai()
        req["messages"][1]["content"] = ""
        reasons = validate_request("openai", req)
        self.assertTrue(any("为空" in r for r in reasons), reasons)

    def test_context_window_overflow_is_rejected(self) -> None:
        req = _legal_openai("x" * 400)
        reasons = validate_request("openai", req, context_window=20)
        self.assertTrue(any("超过场景声明窗口" in r for r in reasons), reasons)

    def test_tool_loop_with_mid_reminder_is_allowed(self) -> None:
        req = {
            "model": "gateway-1",
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "call echo"},
                {
                    "role": "assistant",
                    "content": None,
                    "tool_calls": [
                        {
                            "id": "call-1",
                            "type": "function",
                            "function": {"name": "echo", "arguments": "{}"},
                        }
                    ],
                },
                {"role": "tool", "tool_call_id": "call-1", "content": "pong"},
                {
                    "role": "user",
                    "content": "<system-reminder>tool output provenance</system-reminder>",
                },
                {
                    "role": "assistant",
                    "content": None,
                    "tool_calls": [
                        {
                            "id": "call-2",
                            "type": "function",
                            "function": {"name": "echo", "arguments": "{}"},
                        }
                    ],
                },
                {"role": "tool", "tool_call_id": "call-2", "content": "pong2"},
                {
                    "role": "user",
                    "content": "<system-reminder>turn meter</system-reminder>",
                },
            ],
            "tools": [{"type": "function", "function": {"name": "echo", "parameters": {}}}],
        }
        self.assertEqual(validate_request("openai", req), [])

    def test_assistant_continuation_after_reminder_is_allowed(self) -> None:
        req = {
            "model": "gateway-1",
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "answer briefly"},
                {"role": "assistant", "content": "first answer"},
                {
                    "role": "user",
                    "content": "<system-reminder>Before finishing, verify the answer.</system-reminder>",
                },
                {"role": "assistant", "content": "revised answer"},
                {
                    "role": "user",
                    "content": "<system-reminder>turn meter</system-reminder>",
                },
            ],
        }
        self.assertEqual(validate_request("openai", req), [])

    def test_consecutive_assistants_without_reminder_are_rejected(self) -> None:
        req = {
            "model": "gateway-1",
            "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": "one"},
                {"role": "assistant", "content": "two"},
            ],
        }
        reasons = validate_request("openai", req)
        self.assertTrue(any("连续两个 assistant" in r for r in reasons), reasons)

    def test_consecutive_real_user_messages_are_rejected(self) -> None:
        req = _legal_openai()
        req["messages"].insert(2, {"role": "user", "content": "second real user"})
        reasons = validate_request("openai", req)
        self.assertTrue(any("连续两个 user" in r for r in reasons), reasons)

    def test_tool_schema_is_not_counted_toward_window(self) -> None:
        req = _legal_openai("hi")
        req["tools"] = [
            {
                "type": "function",
                "function": {
                    "name": "bash",
                    "parameters": {"description": "schema-" + ("x" * 4000)},
                },
            }
        ]
        self.assertEqual(validate_request("openai", req, context_window=80), [])

    def test_summarizer_request_may_exceed_declared_window(self) -> None:
        req = {
            "model": "gateway-1",
            "messages": [
                {
                    "role": "user",
                    "content": "你是一个专业的对话摘要助手。" + ("历史" * 200),
                }
            ],
        }
        self.assertEqual(validate_request("openai", req, context_window=40), [])


class DesktopGatewayTests(unittest.TestCase):
    def setUp(self) -> None:
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "text", "text": "ok"}],
            strict=True,
        )

    def tearDown(self) -> None:
        self.gw.release()
        self.gw.close()

    def test_illegal_request_returns_400_and_records_violation(self) -> None:
        req = _legal_openai()
        req["tools"][0]["function"]["name"] = "nope!"
        status, body = _post(self.gw.base_url + "/v1/chat/completions", req)
        self.assertEqual(status, 400)
        self.assertTrue(self.gw.violations)
        self.assertIn(b"violations", body)
        # 非法请求不得消耗脚本队列。
        status_ok, body_ok = _post(
            self.gw.base_url + "/v1/chat/completions", _legal_openai()
        )
        self.assertEqual(status_ok, 200)
        self.assertEqual(_sse_text(body_ok), "ok")

    def test_hang_until_release(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "hang", "reply": {"type": "text", "text": "after-hang"}}],
            strict=True,
        )
        self.gw.arm_hang()
        result: dict = {}

        def worker() -> None:
            result["status"], result["body"] = _post(
                self.gw.base_url + "/v1/chat/completions",
                _legal_openai(),
                timeout=8.0,
            )

        th = threading.Thread(target=worker)
        th.start()
        self.assertTrue(self.gw.wait_until_hanging(timeout=3.0))
        time.sleep(0.1)
        self.assertTrue(th.is_alive())
        self.gw.release()
        th.join(timeout=5.0)
        self.assertEqual(result.get("status"), 200)
        self.assertEqual(_sse_text(result.get("body") or b""), "after-hang")

    def test_slow_stream_emits_first_chunk_before_finish(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[
                {
                    "type": "slow_text",
                    "chunks": ["AAA", "BBB"],
                    "chunk_delay_ms": 250,
                }
            ],
            strict=True,
        )
        req = urllib.request.Request(
            self.gw.base_url + "/v1/chat/completions",
            data=json.dumps(_legal_openai()).encode("utf-8"),
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        started = time.monotonic()
        with urllib.request.urlopen(req, timeout=5.0) as resp:
            first = resp.read(32)
            first_at = time.monotonic()
            rest = resp.read()
        self.assertIn(b"AAA", first + rest)
        self.assertGreaterEqual(time.monotonic() - first_at, 0.15)
        self.assertLess(first_at - started, 1.0)

    def test_disconnect_before_first_packet(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "disconnect", "phase": "before"}],
            strict=True,
        )
        with self.assertRaises((urllib.error.URLError, ConnectionError, TimeoutError, socket.timeout)):
            _post(self.gw.base_url + "/v1/chat/completions", _legal_openai(), timeout=2.0)

    def test_session_scripts_are_isolated(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "text", "text": "default-queue"}],
            strict=True,
        )
        sid_a = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"
        sid_b = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"
        self.gw.bind_session_script(sid_a, [{"type": "text", "text": "reply-A"}])
        self.gw.bind_session_script(sid_b, [{"type": "text", "text": "reply-B"}])
        self.gw.set_session_key_fn(
            lambda request: next(
                (sid for sid in (sid_a, sid_b) if sid in json.dumps(request, ensure_ascii=False)),
                None,
            )
        )
        req_a = _legal_openai(f"session {sid_a}")
        req_b = _legal_openai(f"session {sid_b}")
        _sa, body_a = _post(self.gw.base_url + "/v1/chat/completions", req_a)
        _sb, body_b = _post(self.gw.base_url + "/v1/chat/completions", req_b)
        self.assertEqual(_sse_text(body_a), "reply-A")
        self.assertEqual(_sse_text(body_b), "reply-B")

    def test_exhausted_script_never_falls_back_and_unbound_session_fails(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "text", "text": "only-once"}],
            strict=True,
            expected_requests=2,
        )
        sid_a = "cccccccc-cccc-4ccc-8ccc-cccccccccccc"
        self.gw.bind_session_script(sid_a, [{"type": "text", "text": "bound"}])
        self.gw.set_session_key_fn(lambda request: sid_a if sid_a in json.dumps(request) else None)
        # 未绑定会话不得偷吃全局或已绑定会话脚本。
        status, _body = _post(self.gw.base_url + "/v1/chat/completions", _legal_openai("unknown"))
        self.assertEqual(status, 500)
        self.assertTrue(any("未绑定会话" in r for v in self.gw.violations for r in v["reasons"]))
        # 已绑定脚本耗尽后不回退默认回复。
        self.assertEqual(
            _sse_text(_post(self.gw.base_url + "/v1/chat/completions", _legal_openai(f"session {sid_a} one"))[1]),
            "bound",
        )
        status, body = _post(self.gw.base_url + "/v1/chat/completions", _legal_openai(f"session {sid_a} two"))
        self.assertEqual(status, 500)
        self.assertIn(b"no declared script entry", body)
        self.assertEqual(len(self.gw.requests), 3)
        problems = self.gw.consumption_problems()
        self.assertTrue(any("剩余未消费" in p for p in problems), problems)

    def test_consumption_count_zero_declaration_and_repeat_bound(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[],
            strict=True,
            allow_no_requests=True,
        )
        self.assertEqual(self.gw.consumption_problems(), [])
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "repeat", "reply": {"type": "text", "text": "loop"}}],
            strict=True,
            max_repeat=2,
        )
        for _ in range(2):
            self.assertEqual(
                _sse_text(_post(self.gw.base_url + "/v1/chat/completions", _legal_openai())[1]),
                "loop",
            )
        status, _body = _post(self.gw.base_url + "/v1/chat/completions", _legal_openai())
        self.assertEqual(status, 500)
        self.assertTrue(any("repeat 超过" in r for v in self.gw.violations for r in v["reasons"]))
        self.assertTrue(any("没有声明脚本消费" in p for p in self.gw.consumption_problems()))

    def test_request_meta_redacts_auth_values(self) -> None:
        self.gw.close()
        self.gw = DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "text", "text": "ok"}],
            strict=True,
            expected_requests=1,
        )
        req = urllib.request.Request(
            self.gw.base_url + "/v1/chat/completions",
            data=json.dumps(_legal_openai()).encode("utf-8"),
            headers={
                "Content-Type": "application/json",
                "Authorization": "Bearer top-secret-token",
                "x-api-key": "secret-key",
            },
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=5.0) as resp:
            resp.read()
        meta = self.gw.request_meta[0]
        self.assertNotIn("top-secret-token", json.dumps(meta))
        self.assertNotIn("secret-key", json.dumps(meta))
        self.assertTrue(meta["has_authorization"])
        self.assertTrue(meta["has_x_api_key"])
        self.assertEqual(self.gw.consumption_problems(), [])


class RequiredAssertionGate(unittest.TestCase):
    """回执通过还必须满足清单登记的必需业务断言：登记与验证在这里接通。"""

    def test_每个登记场景的必需断言在源码与结果门禁中一致(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "verification"))
        import check_agent_coverage as cov
        import desktop_results as results
        required_map = cov.desktop_requirements()
        self.assertTrue(required_map)
        for name, required in required_map.items():
            with self.subTest(scenario=name):
                self.assertTrue(required)
                self.assertEqual(sorted(results.required_assertions(name)), sorted(required))

    def test_缺少必要断言的通过回执被拒绝(self):
        import desktop_results as results
        required = results.required_assertions("cross_process_restart")
        receipt = {"scenario": "cross_process_restart", "run_id": "r", "revision": "x", "gitlink": "y",
                   "status": "PASS",
                   "checks": [{"id": n, "name": n, "kind": "business", "status": "pass"} for n in required[:-1]]}
        with self.assertRaisesRegex(ValueError, "缺少必要断言"):
            results.validate_result(receipt, "cross_process_restart", 0, "r", required=required)

    def test_模板必需断言按实际检查名匹配且不得误放行(self):
        import desktop_results as results
        required = ["max_iterations={*} 在迭代触顶后受控收口", "固定文案"]
        passed = {"max_iterations=3 在迭代触顶后受控收口", "session_total_tokens=1 耗尽后下一轮被预算门拦截"}
        self.assertEqual(results.missing_required(required, passed), ["固定文案"])
        self.assertEqual(results.missing_required(required, passed | {"固定文案"}), [])
        # 模板位不能被前缀/后缀以外的文本蒙混：完整匹配，非子串匹配。
        self.assertEqual(results.missing_required(["a{*}b"], {"aXb_extra"}), ["a{*}b"])

    def test_未登记场景不能判定通过(self):
        import desktop_results as results
        with self.assertRaisesRegex(ValueError, "未登记必需断言"):
            results.required_assertions("ghost_scenario")

    def test_并行清单委派场景按各自登记裁决(self):
        import desktop_results as results
        usage = results.required_assertions("usage_stream_recovery_cuts")
        self.assertEqual(len(usage), 3)
        self.assertIn("重试耗尽后回合以失败终态收口", usage)
        self.assertIn("在途回合中切换模型/组/强度/权限均成功且未取消回合",
                      results.required_assertions("inflight_hot_switch"))
        self.assertEqual(results.required_assertions("turn_stream_closed_abort"), [])

    def test_委派场景缺少登记断言的回执被拒绝(self):
        import desktop_results as results
        required = results.required_assertions("usage_stream_recovery_cuts")
        receipt = {"scenario": "usage_stream_recovery_cuts", "run_id": "r", "revision": "x", "gitlink": "y",
                   "status": "PASS",
                   "checks": [{"id": n, "name": n, "kind": "business", "status": "pass"} for n in required[:-1]]}
        with self.assertRaisesRegex(ValueError, "缺少必要断言"):
            results.validate_result(receipt, "usage_stream_recovery_cuts", 0, "r", required=required)


if __name__ == "__main__":
    unittest.main()
