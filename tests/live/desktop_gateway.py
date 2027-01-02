#!/usr/bin/env python3
"""桌面侧 `ScriptedGateway` 子类。

在不修改子模块 `gateway.py` 的前提下，为网关端到端补齐：

- 默认严格请求校验（非法请求回 400，并记入 `violations`）；
- 分块慢速流，便于输出中途插入切换；
- 挂起直到测试放行，便于审批或流式过程中插入动作；
- 首包前断开、文本 / 工具参数 / 思考中断、重试耗尽；
- 按会话隔离脚本队列，避免并发会话抢同一条队列。
"""

from __future__ import annotations

import json
import os
import re
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler
from typing import Any, Callable

_HERE = os.path.dirname(os.path.abspath(__file__))
_REPO_ROOT = os.path.abspath(os.path.join(_HERE, "..", ".."))
_UPSTREAM_FUNCTIONAL = os.path.join(_REPO_ROOT, "zhuye-agent", "tests", "functional")
if _UPSTREAM_FUNCTIONAL not in sys.path:
    sys.path.insert(0, _UPSTREAM_FUNCTIONAL)
if _HERE not in sys.path:
    sys.path.insert(0, _HERE)

from gateway import ScriptedGateway  # noqa: E402

from desktop_gateway_validate import request_blob, validate_request  # noqa: E402

# 桌面侧新增的脚本条目类型；其余类型仍走上游 `_normalize` / `_render`。
_DESKTOP_TYPES = {
    "hang",
    "slow_text",
    "disconnect",
    "retry_exhausted",
}

_SESSION_RE = re.compile(
    r"(?:Resumed session |session_id[=:]\"?|\"session_id\":\s*\")([0-9a-fA-F-]{36})"
)


class DesktopScriptedGateway(ScriptedGateway):
    """带严格校验与桌面测试钩子的脚本化假网关。"""

    def __init__(
        self,
        dialect: str = "openai",
        script: list[dict[str, Any]] | None = None,
        port: int = 0,
        usage: dict[str, int] | None = None,
        router: Callable[[dict[str, Any], int], list[dict[str, Any]] | None] | None = None,
        *,
        strict: bool = True,
        context_window: int | None = None,
        session_key_fn: Callable[[dict[str, Any]], str | None] | None = None,
        max_repeat: int = 8,
        expected_requests: int | None = None,
        allow_no_requests: bool = False,
    ) -> None:
        # 这些字段必须在 super().__init__ 之前就绪：父类构造会立刻启动服务线程。
        self.strict = bool(strict)
        self.context_window = int(context_window) if context_window is not None else None
        self.violations: list[dict[str, Any]] = []
        self.session_key_fn = session_key_fn
        self._session_scripts: dict[str, list[dict[str, Any]]] = {}
        self._session_repeating: dict[str, dict[str, Any] | None] = {}
        self.consumed: list[dict[str, Any]] = []
        self.expected_requests = expected_requests
        self.allow_no_requests = bool(allow_no_requests)
        if int(max_repeat) <= 0:
            raise ValueError("max_repeat 必须为正整数")
        self.max_repeat = int(max_repeat)
        self._repeat_counts: dict[str, int] = {}
        self._hang_gate = threading.Event()
        self._hang_gate.set()
        self._hanging = threading.Event()
        self._hang_lock = threading.Lock()
        self._violations_lock = threading.Lock()
        super().__init__(
            dialect=dialect,
            script=script,
            port=port,
            usage=usage,
            router=router,
        )
        for entry in self._queue:
            entry.setdefault("_source", "script")
            entry.setdefault("_optional", entry.get("optional") is True)

    def set_expectations(
        self,
        *,
        expected_requests: int | None = None,
        allow_no_requests: bool = False,
    ) -> None:
        """显式声明请求总次数；零请求也必须由场景写明，不能自动通过。"""
        if expected_requests is not None and int(expected_requests) < 0:
            raise ValueError("expected_requests 不能为负数")
        if expected_requests is not None and allow_no_requests and int(expected_requests) != 0:
            raise ValueError("零请求声明与非零次数冲突")
        with self._lock:
            self.expected_requests = None if expected_requests is None else int(expected_requests)
            self.allow_no_requests = bool(allow_no_requests)

    # ── 测试控制面 ────────────────────────────────────────────────────────

    def bind_session_script(self, session_key: str, script: list[dict[str, Any]]) -> None:
        """为指定会话绑定独立脚本队列；未绑定的请求仍走默认队列。"""
        key = str(session_key)
        with self._lock:
            normalized = [self._normalize(entry) for entry in script]
            for entry in normalized:
                entry.setdefault("_source", "session_script")
                entry.setdefault("_session_key", key)
                entry.setdefault("_optional", entry.get("optional") is True)
            self._session_scripts[key] = normalized
            self._session_repeating[key] = None
            self._repeat_counts.pop(key, None)

    def set_session_key_fn(
        self, fn: Callable[[dict[str, Any]], str | None] | None
    ) -> None:
        """注册从请求体提取会话键的函数；返回 None 时回退默认提取。"""
        self.session_key_fn = fn

    def arm_hang(self) -> None:
        """预先落下闸门：下一条 `hang` 或带 `hang` 标记的条目会阻塞到 `release`。"""
        with self._hang_lock:
            self._hang_gate.clear()

    def wait_until_hanging(self, timeout: float = 10.0) -> bool:
        """等到网关进入挂起态；超时返回 False。"""
        return self._hanging.wait(timeout=timeout)

    def release(self) -> None:
        """放行当前挂起的响应。"""
        with self._hang_lock:
            self._hanging.clear()
            self._hang_gate.set()

    def violation_summary(self) -> str:
        if not self.violations:
            return ""
        parts = []
        for item in self.violations:
            reasons = "; ".join(item.get("reasons") or [])
            parts.append(f"#{item.get('req_no')}: {reasons}")
        return " | ".join(parts)

    def consumption_problems(self) -> list[str]:
        """核对脚本消费、请求总数和跨会话隔离；只给问题清单，不改写结果。"""
        problems: list[str] = []
        with self._lock:
            count = len(self.requests)
            if self.expected_requests is not None and count != self.expected_requests:
                problems.append(f"请求次数应为 {self.expected_requests}，实际 {count}")
            elif count == 0 and not self.allow_no_requests:
                problems.append("请求次数为零且场景未显式声明零请求")
            if count and len(self.consumed) != count:
                problems.append(f"{count - len(self.consumed)} 次请求没有声明脚本消费")
            leftovers = [
                entry.get("type") or "?"
                for entry in self._queue
                if not entry.get("_optional") and entry.get("type") != "end_repeat"
            ]
            if leftovers:
                problems.append(f"全局脚本剩余未消费 {leftovers}")
            for key, queue in self._session_scripts.items():
                left = [
                    entry.get("type") or "?"
                    for entry in queue
                    if not entry.get("_optional") and entry.get("type") != "end_repeat"
                ]
                if left:
                    problems.append(f"会话 {key} 脚本剩余未消费 {left}")
        return problems

    # ── 脚本归一 ──────────────────────────────────────────────────────────

    def _normalize(self, entry: Any) -> dict[str, Any]:
        if isinstance(entry, str):
            entry = json.loads(entry)
        if isinstance(entry, dict) and entry.get("type") in _DESKTOP_TYPES:
            normalized = dict(entry)
            if normalized["type"] == "hang":
                reply = normalized.get("reply") or {"type": "text", "text": "hang-released"}
                normalized["_reply"] = super()._normalize(reply)
            if normalized["type"] == "slow_text":
                text = str(normalized.get("text") or "")
                normalized["_reply"] = super()._normalize({"type": "text", "text": text})
            return normalized
        # 允许在上游合法条目上附加桌面侧传输字段（慢速、挂起、中断）。
        extra_keys = ("chunk_delay_ms", "hang", "disconnect_after")
        extras = {}
        payload = entry
        if isinstance(entry, dict) and any(k in entry for k in extra_keys):
            payload = {k: v for k, v in entry.items() if k not in extra_keys}
            extras = {k: entry[k] for k in extra_keys if k in entry}
        normalized = super()._normalize(payload)
        if extras:
            normalized = {**normalized, **extras}
        return normalized

    # ── 请求处理 ──────────────────────────────────────────────────────────

    def _handle_post(self, handler: BaseHTTPRequestHandler) -> None:
        length = int(handler.headers.get("Content-Length") or 0)
        body = handler.rfile.read(length)
        try:
            parsed = json.loads(body) if body else {}
        except json.JSONDecodeError:
            parsed = {}
        if not isinstance(parsed, dict):
            parsed = {}

        with self._lock:
            self.requests.append(parsed)
            # 只记录认证头是否出现，绝不把原始值或凭据写入任何工件。
            self.request_meta.append(
                {
                    "path": handler.path,
                    "has_authorization": bool(handler.headers.get("authorization")),
                    "has_x_api_key": bool(handler.headers.get("x-api-key")),
                    "has_x_goog_api_key": bool(handler.headers.get("x-goog-api-key")),
                }
            )
            req_no = len(self.requests)

        if self.strict:
            reasons = validate_request(
                self.dialect, parsed, context_window=self.context_window
            )
            if reasons:
                with self._violations_lock:
                    self.violations.append(
                        {"req_no": req_no, "reasons": reasons, "path": handler.path}
                    )
                self._write_json(
                    handler,
                    400,
                    {
                        "error": {
                            "message": "desktop strict gateway rejected request",
                            "violations": reasons,
                        }
                    },
                )
                return

        session_key = self._resolve_session_key(parsed)
        with self._lock:
            entry = self._next_entry_for(session_key, parsed, req_no)
            if entry is not None and entry.get("type") == "repeat":
                repeat_key = session_key if entry.get("_source") == "session_script" else "__global__"
                count = self._repeat_counts.get(repeat_key, 0) + 1
                self._repeat_counts[repeat_key] = count
                if count > self.max_repeat:
                    self._record_violation_locked(
                        req_no, f"repeat 超过显式上界 {self.max_repeat}", handler.path
                    )
                    entry = None
            elif entry is not None:
                repeat_key = session_key if entry.get("_source") == "session_script" else "__global__"
                self._repeat_counts[repeat_key] = 0
            if entry is not None:
                source = "repeat" if entry.get("type") == "repeat" else entry.get("_source", "script")
                self.consumed.append({
                    "req_no": req_no,
                    "source": source,
                    "type": entry.get("type"),
                    "session_key": entry.get("_session_key") if source == "session_script" else session_key,
                    "path": handler.path,
                })
            else:
                if not self.violations or self.violations[-1].get("req_no") != req_no:
                    self._record_violation_locked(
                        req_no, "没有可用脚本、路由未命中或耗尽且未声明默认回复", handler.path
                    )
        if entry is None:
            self._write_json(
                handler, 500,
                {"error": {"message": "desktop strict gateway has no declared script entry"}},
            )
            return

        try:
            self._dispatch_entry(handler, entry, parsed, req_no)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            return

    def _record_violation_locked(self, req_no: int, reason: str, path: str) -> None:
        with self._violations_lock:
            self.violations.append({"req_no": req_no, "reasons": [reason], "path": path})

    @staticmethod
    def _tag_router(entries: list[dict[str, Any]], session_key: str | None) -> None:
        for entry in entries:
            entry["_source"] = "router"
            if session_key is not None:
                entry["_session_key"] = session_key
            entry.setdefault("_optional", entry.get("optional") is True)

    def _next_entry_for(
        self, session_key: str | None, parsed: dict[str, Any], req_no: int
    ) -> dict[str, Any] | None:
        """按明确会话键或全局队列消费；无脚本时不回退默认回复。
        已绑定会话脚本时，未绑定会话的请求视为跨会话消费并失败。"""
        if self._session_scripts:
            if not session_key or session_key not in self._session_scripts:
                self._record_violation_locked(
                    req_no, "未绑定会话尝试消费网关脚本", "/"
                )
                return None
        if session_key and session_key in self._session_scripts:
            return self._pop_queue(
                self._session_scripts[session_key],
                session_key,
                parsed,
                req_no,
                isolated=True,
            )
        if self.router is not None and self._repeating is None and not self._queue:
            routed = self.router(parsed, req_no)
            if routed is not None:
                normalized = [self._normalize(e) for e in routed]
                self._tag_router(normalized, None)
                self._queue = normalized
        return self._next_entry()

    def _next_entry(self) -> dict[str, Any] | None:
        """默认队列取条目；`retry_exhausted` 与 `repeat` 一样进入粘滞态。"""
        entry = super()._next_entry()
        if entry is not None and entry.get("type") == "retry_exhausted":
            self._repeating = entry
        return entry

    def _pop_queue(
        self,
        queue: list[dict[str, Any]],
        session_key: str,
        parsed: dict[str, Any],
        req_no: int,
        *,
        isolated: bool,
    ) -> dict[str, Any] | None:
        repeating = self._session_repeating.get(session_key) if isolated else self._repeating
        if repeating is not None and queue and queue[0].get("type") == "end_repeat":
            queue.pop(0)
            repeating = None
            if isolated:
                self._session_repeating[session_key] = None
            else:
                self._repeating = None
        if repeating is not None:
            return repeating
        if not queue:
            if isolated and self.router is not None:
                routed = self.router(parsed, req_no)
                if routed is not None:
                    normalized = [self._normalize(e) for e in routed]
                    self._tag_router(normalized, session_key)
                    queue.extend(normalized)
            if not queue:
                return None
        entry = queue.pop(0)
        entry.setdefault("_source", "session_script" if isolated else "script")
        if entry.get("type") in ("repeat", "retry_exhausted"):
            if isolated:
                self._session_repeating[session_key] = entry
            else:
                self._repeating = entry
        return entry

    def _resolve_session_key(self, request: dict[str, Any]) -> str | None:
        if self.session_key_fn is not None:
            try:
                key = self.session_key_fn(request)
            except Exception:
                key = None
            if key:
                return str(key)
        blob = request_blob(request)
        matched = _SESSION_RE.search(blob)
        if matched:
            return matched.group(1)
        return None

    # ── 响应分发 ──────────────────────────────────────────────────────────

    def _dispatch_entry(
        self,
        handler: BaseHTTPRequestHandler,
        entry: dict[str, Any],
        request: dict[str, Any],
        req_no: int,
    ) -> None:
        etype = entry.get("type")
        if etype == "retry_exhausted":
            self._disconnect(handler, phase="before")
            return
        if etype == "disconnect":
            self._emit_disconnect(handler, entry, request, req_no)
            return
        if etype == "hang" or entry.get("hang"):
            self._emit_hang(handler, entry, request, req_no)
            return
        if etype == "slow_text" or entry.get("chunk_delay_ms"):
            self._emit_slow(handler, entry, request, req_no)
            return
        if entry.get("disconnect_after"):
            self._emit_partial_then_disconnect(
                handler, entry, request, req_no, str(entry.get("disconnect_after"))
            )
            return

        status, content_type, payload, extra_headers = self._render(entry, request, req_no)
        handler.send_response(status)
        handler.send_header("Content-Type", content_type)
        for key, value in extra_headers:
            handler.send_header(key, value)
        handler.send_header("Content-Length", str(len(payload)))
        handler.end_headers()
        handler.wfile.write(payload)

    def _emit_hang(
        self,
        handler: BaseHTTPRequestHandler,
        entry: dict[str, Any],
        request: dict[str, Any],
        req_no: int,
    ) -> None:
        reply = entry.get("_reply") if entry.get("type") == "hang" else entry
        timeout = float(entry.get("hang_timeout") or 60.0)
        prefix = entry.get("prefix")
        if isinstance(prefix, dict):
            # 先吐出前缀分片，再挂起，便于「输出中途」插入动作。
            prefix_entry = self._normalize(prefix)
            _status, content_type, payload, _headers = self._render(
                prefix_entry, request, req_no
            )
            frames = _split_sse_frames(payload)
            self._begin_sse(handler, content_type or "text/event-stream")
            if frames:
                handler.wfile.write(frames[0])
                handler.wfile.flush()
            self._wait_hang(timeout)
            for frame in frames[1:]:
                handler.wfile.write(frame)
                handler.wfile.flush()
            # 前缀流已经带终态帧时不再叠加第二段完整回复，避免重复 [DONE]。
            if entry.get("type") != "hang" or not entry.get("reply"):
                return
        else:
            # 未预先 arm 时由 hang 条目自己落闸；已 arm 则直接等待放行。
            self._wait_hang(timeout)

        status, content_type, payload, extra_headers = self._render(
            reply if isinstance(reply, dict) else {"type": "text", "text": "hang-released"},
            request,
            req_no,
        )
        if prefix:
            handler.wfile.write(payload)
            handler.wfile.flush()
            return
        handler.send_response(status)
        handler.send_header("Content-Type", content_type)
        for key, value in extra_headers:
            handler.send_header(key, value)
        handler.send_header("Content-Length", str(len(payload)))
        handler.end_headers()
        handler.wfile.write(payload)

    def _wait_hang(self, timeout: float) -> None:
        """进入挂起态并阻塞到 `release()`；超时后自动放行，避免测试死锁。"""
        with self._hang_lock:
            if self._hang_gate.is_set():
                self._hang_gate.clear()
            self._hanging.set()
        self._hang_gate.wait(timeout=timeout)
        with self._hang_lock:
            self._hanging.clear()
            self._hang_gate.set()

    def _emit_slow(
        self,
        handler: BaseHTTPRequestHandler,
        entry: dict[str, Any],
        request: dict[str, Any],
        req_no: int,
    ) -> None:
        render_entry = entry.get("_reply") if entry.get("type") == "slow_text" else entry
        if entry.get("type") == "slow_text" and entry.get("chunks"):
            payload = self._render_slow_chunks(entry, request, req_no)
            content_type = "text/event-stream"
            status = 200
            extra_headers: list[tuple[str, str]] = []
        else:
            status, content_type, payload, extra_headers = self._render(
                render_entry if isinstance(render_entry, dict) else entry,
                request,
                req_no,
            )
        delay_ms = float(entry.get("chunk_delay_ms") or entry.get("delay_ms") or 150)
        frames = _split_sse_frames(payload) if content_type.startswith("text/event-stream") else [payload]
        if status != 200 or not content_type.startswith("text/event-stream"):
            handler.send_response(status)
            handler.send_header("Content-Type", content_type)
            for key, value in extra_headers:
                handler.send_header(key, value)
            handler.send_header("Content-Length", str(len(payload)))
            handler.end_headers()
            handler.wfile.write(payload)
            return
        self._begin_sse(handler, content_type)
        for idx, frame in enumerate(frames):
            handler.wfile.write(frame)
            handler.wfile.flush()
            if idx + 1 < len(frames) and delay_ms > 0:
                time.sleep(delay_ms / 1000.0)
            if entry.get("hang") and idx == 0:
                self._hanging.set()
                self._hang_gate.clear()
                self._hang_gate.wait(timeout=float(entry.get("hang_timeout") or 60.0))
                self._hanging.clear()

    def _render_slow_chunks(
        self, entry: dict[str, Any], request: dict[str, Any], req_no: int
    ) -> bytes:
        """按脚本给出的文本分片逐段渲染，保证中途切换时客户端已看到前缀。"""
        chunks = [str(c) for c in (entry.get("chunks") or [])]
        if not chunks:
            chunks = [str(entry.get("text") or "")]
        model = request.get("model") or "fake-model"
        if self.dialect == "anthropic":
            frames = [
                self._anthropic_frame(
                    "message_start",
                    {
                        "type": "message_start",
                        "message": {
                            "id": f"msg-fake-{req_no}",
                            "model": "claude-fake",
                            "usage": self._anthropic_start_usage(entry),
                        },
                    },
                ),
                self._anthropic_frame(
                    "content_block_start",
                    {
                        "type": "content_block_start",
                        "index": 0,
                        "content_block": {"type": "text", "text": ""},
                    },
                ),
            ]
            for piece in chunks:
                frames.append(
                    self._anthropic_frame(
                        "content_block_delta",
                        {
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": {"type": "text_delta", "text": piece},
                        },
                    )
                )
            frames.append(
                self._anthropic_frame(
                    "content_block_stop", {"type": "content_block_stop", "index": 0}
                )
            )
            frames.append(
                self._anthropic_frame(
                    "message_delta",
                    {
                        "type": "message_delta",
                        "delta": {"stop_reason": "end_turn"},
                        "usage": {"output_tokens": self._usage_for(entry)["output"]},
                    },
                )
            )
            frames.append(self._anthropic_frame("message_stop", {"type": "message_stop"}))
            return "".join(frames).encode()
        if self.dialect == "google":
            frames = [self._google_frame([{"text": piece}], req_no) for piece in chunks]
            frames.append(
                self._google_frame([], req_no, finish="STOP", usage=self._usage_for(entry))
            )
            return "".join(frames).encode()
        frames = [self._openai_chunk(model, {"content": piece}) for piece in chunks]
        frames.append(self._openai_chunk(model, {}, finish_reason="stop"))
        frames.append(self._openai_usage_chunk(model, self._usage_for(entry)))
        frames.append("data: [DONE]\n\n")
        return "".join(frames).encode()

    def _emit_disconnect(
        self,
        handler: BaseHTTPRequestHandler,
        entry: dict[str, Any],
        request: dict[str, Any],
        req_no: int,
    ) -> None:
        phase = str(entry.get("phase") or "before")
        self._emit_partial_then_disconnect(handler, entry, request, req_no, phase)

    def _emit_partial_then_disconnect(
        self,
        handler: BaseHTTPRequestHandler,
        entry: dict[str, Any],
        request: dict[str, Any],
        req_no: int,
        phase: str,
    ) -> None:
        if phase in ("before", "headers"):
            self._disconnect(handler, phase="before")
            return
        self._begin_sse(handler, "text/event-stream")
        for frame in self._partial_frames(phase, entry, request, req_no):
            handler.wfile.write(frame)
            handler.wfile.flush()
        self._disconnect(handler, phase="mid")

    def _partial_frames(
        self,
        phase: str,
        entry: dict[str, Any],
        request: dict[str, Any],
        req_no: int,
    ) -> list[bytes]:
        model = request.get("model") or "fake-model"
        text = str(entry.get("text") or "半截")
        tool_name = str(entry.get("name") or "echo")
        if phase in ("thinking", "disconnect_thinking"):
            if self.dialect == "anthropic":
                return [
                    self._anthropic_frame(
                        "message_start",
                        {
                            "type": "message_start",
                            "message": {
                                "id": f"msg-fake-{req_no}",
                                "model": "claude-fake",
                                "usage": {"input_tokens": 8},
                            },
                        },
                    ).encode(),
                    self._anthropic_frame(
                        "content_block_start",
                        {
                            "type": "content_block_start",
                            "index": 0,
                            "content_block": {"type": "thinking", "thinking": ""},
                        },
                    ).encode(),
                    self._anthropic_frame(
                        "content_block_delta",
                        {
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": {"type": "thinking_delta", "thinking": text},
                        },
                    ).encode(),
                ]
            if self.dialect == "google":
                return [self._google_frame([{"text": text, "thought": True}], req_no).encode()]
            return [
                self._openai_chunk(model, {"reasoning_content": text}).encode(),
            ]
        if phase in ("tool_args", "tool", "disconnect_tool_args"):
            if self.dialect == "anthropic":
                return [
                    self._anthropic_frame(
                        "message_start",
                        {
                            "type": "message_start",
                            "message": {
                                "id": f"msg-fake-{req_no}",
                                "model": "claude-fake",
                                "usage": {"input_tokens": 8},
                            },
                        },
                    ).encode(),
                    self._anthropic_frame(
                        "content_block_start",
                        {
                            "type": "content_block_start",
                            "index": 0,
                            "content_block": {
                                "type": "tool_use",
                                "id": f"toolu-{req_no}",
                                "name": tool_name,
                                "input": {},
                            },
                        },
                    ).encode(),
                    self._anthropic_frame(
                        "content_block_delta",
                        {
                            "type": "content_block_delta",
                            "index": 0,
                            "delta": {
                                "type": "input_json_delta",
                                "partial_json": '{"text":',
                            },
                        },
                    ).encode(),
                ]
            if self.dialect == "google":
                return [
                    self._google_frame(
                        [{"functionCall": {"name": tool_name, "args": {}}}], req_no
                    ).encode()
                ]
            return [
                self._openai_chunk(
                    model,
                    {
                        "tool_calls": [
                            {
                                "index": 0,
                                "id": f"call-{req_no}",
                                "type": "function",
                                "function": {"name": tool_name, "arguments": '{"text":'},
                            }
                        ]
                    },
                ).encode()
            ]
        # 默认按文本中断处理。
        if self.dialect == "anthropic":
            return [
                self._anthropic_frame(
                    "message_start",
                    {
                        "type": "message_start",
                        "message": {
                            "id": f"msg-fake-{req_no}",
                            "model": "claude-fake",
                            "usage": {"input_tokens": 8},
                        },
                    },
                ).encode(),
                self._anthropic_frame(
                    "content_block_start",
                    {
                        "type": "content_block_start",
                        "index": 0,
                        "content_block": {"type": "text", "text": ""},
                    },
                ).encode(),
                self._anthropic_frame(
                    "content_block_delta",
                    {
                        "type": "content_block_delta",
                        "index": 0,
                        "delta": {"type": "text_delta", "text": text},
                    },
                ).encode(),
            ]
        if self.dialect == "google":
            return [self._google_frame([{"text": text}], req_no).encode()]
        return [self._openai_chunk(model, {"content": text}).encode()]

    def _begin_sse(self, handler: BaseHTTPRequestHandler, content_type: str) -> None:
        handler.send_response(200)
        handler.send_header("Content-Type", content_type)
        handler.send_header("Cache-Control", "no-cache")
        handler.send_header("Connection", "close")
        handler.end_headers()
        handler.close_connection = True

    def _disconnect(self, handler: BaseHTTPRequestHandler, *, phase: str) -> None:
        handler.close_connection = True
        conn = handler.connection
        try:
            if phase == "before":
                # 首包前断开：不写状态行，直接拆连接。
                conn.shutdown(socket.SHUT_RDWR)
            else:
                try:
                    handler.wfile.flush()
                except Exception:
                    pass
                conn.shutdown(socket.SHUT_WR)
        except OSError:
            pass
        try:
            conn.close()
        except OSError:
            pass

    def _write_json(self, handler: BaseHTTPRequestHandler, status: int, payload: dict) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        handler.send_response(status)
        handler.send_header("Content-Type", "application/json")
        handler.send_header("Content-Length", str(len(body)))
        handler.end_headers()
        handler.wfile.write(body)


def _split_sse_frames(payload: bytes) -> list[bytes]:
    """按 SSE 空行切帧，保留分隔符，便于逐帧 flush。"""
    if not payload:
        return []
    text = payload.decode("utf-8")
    parts = text.split("\n\n")
    frames: list[bytes] = []
    for idx, part in enumerate(parts):
        if part == "" and idx == len(parts) - 1:
            continue
        frames.append((part + "\n\n").encode("utf-8"))
    return frames or [payload]
