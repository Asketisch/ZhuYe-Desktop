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
        req_a = _legal_openai(f"session {sid_a}")
        req_b = _legal_openai(f"session {sid_b}")
        _sa, body_a = _post(self.gw.base_url + "/v1/chat/completions", req_a)
        _sb, body_b = _post(self.gw.base_url + "/v1/chat/completions", req_b)
        self.assertEqual(_sse_text(body_a), "reply-A")
        self.assertEqual(_sse_text(body_b), "reply-B")


if __name__ == "__main__":
    unittest.main()
