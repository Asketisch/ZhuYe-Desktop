#!/usr/bin/env python3
"""纯 Rust GPUI 窗口冒烟使用的隔离本地 mock Anthropic SSE 网关。"""

from __future__ import annotations

import json
import socketserver
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class _FastThreadingHTTPServer(ThreadingHTTPServer):
    """绑定 127.0.0.1 时跳过 `socket.getfqdn()`，防止 macOS VM 反向 DNS 超时阻塞。"""

    def server_bind(self) -> None:
        socketserver.TCPServer.server_bind(self)
        _, port = self.server_address[:2]
        self.server_name = "127.0.0.1"
        self.server_port = port


def sse_events() -> bytes:
    events = [
        (
            "message_start",
            {
                "type": "message_start",
                "message": {
                    "id": "gpui-window-smoke",
                    "model": "mock-model",
                    "usage": {"input_tokens": 8},
                },
            },
        ),
        (
            "content_block_start",
            {
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "text", "text": ""},
            },
        ),
        (
            "content_block_delta",
            {
                "type": "content_block_delta",
                "index": 0,
                "delta": {"type": "text_delta", "text": "gpui window ok"},
            },
        ),
        ("content_block_stop", {"type": "content_block_stop", "index": 0}),
        (
            "message_delta",
            {
                "type": "message_delta",
                "delta": {"stop_reason": "end_turn"},
                "usage": {"output_tokens": 3},
            },
        ),
        ("message_stop", {"type": "message_stop"}),
    ]
    lines = []
    for name, payload in events:
        lines.append(f"event: {name}\ndata: {json.dumps(payload)}\n\n")
    return "".join(lines).encode("utf-8")


class Handler(BaseHTTPRequestHandler):
    def do_POST(self) -> None:
        length = int(self.headers.get("Content-Length") or "0")
        if length:
            self.rfile.read(length)
        if self.path != "/v1/messages":
            self.send_response(404)
            self.end_headers()
            return
        body = sse_events()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:
        return


def main() -> int:
    if len(sys.argv) < 2:
        sys.stderr.write("用法: mock_provider.py <port_file>\n")
        return 2
    port_file = Path(sys.argv[1])
    server = _FastThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port_file.write_text(f"{server.server_port}\n", encoding="utf-8")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
