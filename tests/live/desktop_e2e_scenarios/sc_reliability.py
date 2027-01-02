"""reliability 组场景：配置热重载与模型目录、多模型容灾与三方言 Wire、SSE 断流恢复与缓存指标。

- `config_reload_and_models`: `zhuye_get/save_config` 热重载(`config_reloaded`) +
  `zhuye_set_model` 热切 + `zhuye_agent_status` / `config_info` / `credential_pool_status` /
  `effort_capability` / `lookup_model_abilities` / 本地伪造点测 `list_provider_models` & `test_provider_chat`;
- `routing_failover_and_dialects`(`gateway_only=True`): 组内 429 切换 + 跨组 `fallbacks` +
  `ALL_CREDENTIALS_EXHAUSTED` + `[routing.main.complexity]` + Google Gemini + OpenAI Responses API;
- `stream_recovery_and_cache`(`gateway_only=True`): 半截断流 `agent_message_reset` +
  半截工具零副作用 + `cached_tokens` / `cache_write_tokens` + `[cache_warming]` 后台保温。
"""

from __future__ import annotations

import json
import os
import socket
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


def _start_probe_provider():
    seen_paths: list[str] = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            seen_paths.append(f"GET {self.path}")
            body = json.dumps(
                {
                    "object": "list",
                    "data": [
                        {"id": "probe-fast-1", "object": "model"},
                        {"id": "probe-free:free", "object": "model"},
                    ],
                }
            ).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self) -> None:
            seen_paths.append(f"POST {self.path}")
            body = json.dumps(
                {
                    "id": "chat-probe-1",
                    "model": "probe-fast-1",
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": "PROBE_CHAT_OK"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 5, "completion_tokens": 2, "total_tokens": 7},
                }
            ).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args) -> None:
            pass

    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    return srv, th, seen_paths


# ── 1) config_reload_and_models ──────────────────────────────────────────────


def _run_config_reload_and_models(cx: lib.DesktopCtx) -> None:
    from desktop_gateway import DesktopScriptedGateway

    srv, th, seen_paths = _start_probe_provider()
    second_gw = (
        DesktopScriptedGateway(
            dialect="openai",
            script=[{"type": "request_echo"}],
            strict=True,
            expected_requests=1,
        )
        if cx.gateway
        else None
    )
    try:
        extra_groups = (
            [{"id": "alt", "endpoint": "openai", "api_key": "", "base_url": second_gw.base_url, "model": "alt-model-2"}]
            if cx.gateway and second_gw
            else []
        )
        env = cx.env(
            extra_groups=extra_groups,
            extra_gateways=[second_gw] if second_gw else None,
            script_override=[{"type": "request_echo"}, _text("配置保存后正常对话")] if cx.gateway else None,
            gateway_expected_requests=2 if cx.gateway else None,
        )
        app = cx.session(env)
        t_before = app.turn("配置保存前正常对话。", timeout=cx.timeout())

        # 1) 状态与能力查询族 IPC
        st = app.invoke("zhuye_agent_status")
        cfg_text = str(app.invoke("zhuye_get_config"))
        cfg_info = app.invoke("zhuye_config_info")
        pool = app.invoke("zhuye_credential_pool_status")
        effort_cap = app.invoke("zhuye_effort_capability")
        abilities = app.invoke("zhuye_lookup_model_abilities", {"modelId": "claude-sonnet-4"})

        # 2) zhuye_list_provider_models + zhuye_test_provider_chat 对接本地伪造 OpenAI 端点
        probe_base = f"http://127.0.0.1:{srv.server_port}"
        listed_models = app.invoke(
            "zhuye_list_provider_models",
            {"baseUrl": probe_base, "apiKey": "", "endpoint": "openai"},
        )
        chat_test = app.invoke(
            "zhuye_test_provider_chat",
            {"baseUrl": probe_base, "apiKey": "", "endpoint": "openai", "model": "probe-fast-1"},
        )
        query_ok = (
            isinstance(st, dict)
            and "[active]" in cfg_text
            and cfg_info.get("exists") is True
            and isinstance(pool, (dict, list))
            and isinstance(effort_cap, dict)
            and isinstance(abilities, dict)
            and len(listed_models.get("models") or []) >= 2
            and bool(chat_test)
            and any("GET /models" in p for p in seen_paths)
            and any("POST /chat/completions" in p for p in seen_paths)
        )
        cx.checks.add(
            "agent_status/config_info/credential_pool/effort_cap/abilities/provider探活 全通过",
            query_ok,
            f"seen_paths={seen_paths}, models={len(listed_models.get('models') or [])}",
        )

        # 3) zhuye_save_config 热重载（触发 config_reloaded）+ zhuye_set_model 热切模型
        new_toml = cfg_text.replace("[active]\n", "[active]\nmax_iterations = 77\n", 1)
        app.invoke("zhuye_save_config", {"toml": new_toml})
        # 验证落盘可见（zhuye_save_config 会序列化结构化字段，剥离未知段与注释）
        saved_disk = open(os.path.join(env.zhuye_home, "config.toml"), encoding="utf-8").read()
        t_after = app.turn("配置保存后确认会话可续聊。", timeout=cx.timeout())
        after_ok = (t_after.succeeded and t_before.succeeded and bool(t_after.final_text)
                    and ("配置保存后正常对话" in t_after.text if cx.gateway else True))
        cx.checks.add(
            "zhuye_save_config 落盘并保持当前模型会话可续聊",
            "max_iterations = 77" in saved_disk and after_ok,
            f"config_exists={cfg_info.get('exists')}, before={t_before.status}, after={t_after.status}",
        )

        if cx.gateway and second_gw:
            app.invoke("zhuye_set_model", {"group": "alt", "model": "alt-model-2"})
            t_alt = app.turn("确认当前模型已切换。", timeout=cx.timeout())
            alt_model = (lib.last_json(t_alt.text) or {}).get("model")
            alt_reqs = list(getattr(second_gw, "requests", []) or [])
            hit_alt_endpoint = any(
                str(req.get("model") or "") == "alt-model-2" for req in alt_reqs if isinstance(req, dict)
            )
            cx.checks.add(
                "zhuye_save_config 热落盘与 zhuye_set_model 切换到 alt-model-2 生效",
                "max_iterations = 77" in saved_disk
                and t_alt.succeeded
                and alt_model == "alt-model-2"
                and hit_alt_endpoint,
                f"alt_model={alt_model!r}, hit_alt_endpoint={hit_alt_endpoint}, alt_reqs={len(alt_reqs)}",
            )
    finally:
        srv.shutdown()
        th.join(timeout=5)
        srv.server_close()


CONFIG_RELOAD_MODELS = lib.Scenario(
    "config_reload_and_models",
    "配置热重载 + 模型切换 + 状态/凭据池/能力查询 + Provider 清单与连通性探活",
    _run_config_reload_and_models,
    effort="low",
)


# ── 2) routing_failover_and_dialects ─────────────────────────────────────────


def _start_responses_api_server():
    reqs: list[dict] = []
    paths: list[str] = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self) -> None:
            paths.append(self.path)
            reqs.append(json.loads(self.rfile.read(int(self.headers.get("Content-Length") or "0"))))
            if len(reqs) == 1:
                frames = [
                    ("response.created", {"response": {"id": "r1", "model": "resp-1"}}),
                    (
                        "response.output_item.added",
                        {
                            "output_index": 0,
                            "item": {
                                "type": "function_call",
                                "id": "fc-1",
                                "call_id": "call-r1",
                                "name": "echo",
                                "arguments": "",
                            },
                        },
                    ),
                    ("response.function_call_arguments.delta", {"output_index": 0, "item_id": "fc-1", "delta": '{"text":'}),
                    (
                        "response.function_call_arguments.delta",
                        {"output_index": 0, "item_id": "fc-1", "delta": '"responses-wire-ok"}'},
                    ),
                    (
                        "response.function_call_arguments.done",
                        {"output_index": 0, "item_id": "fc-1", "arguments": '{"text":"responses-wire-ok"}'},
                    ),
                    ("response.completed", {"response": {"id": "r1", "usage": {"input_tokens": 15, "output_tokens": 6}}}),
                ]
            else:
                frames = [
                    ("response.output_text.delta", {"delta": "Responses 回路完成"}),
                    ("response.completed", {"response": {"id": "r2", "usage": {"input_tokens": 20, "output_tokens": 5}}}),
                ]
            body = "".join(f"event: {ev}\ndata: {json.dumps(d, ensure_ascii=False)}\n\n" for ev, d in frames).encode(
                "utf-8"
            )
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args) -> None:
            pass

    srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    return srv, th, reqs, paths


def _run_routing_failover_dialects(cx: lib.DesktopCtx) -> None:
    from desktop_gateway import DesktopScriptedGateway

    # 1) 429 同组凭据切换（primary -> backup）+ 全灭 ALL_CREDENTIALS_EXHAUSTED
    env1 = cx.env(
        credentials=[{"label": "primary", "api_key": "pk-1"}, {"label": "backup", "api_key": "bk-2"}],
        script_override=[
            {"type": "status", "code": 429, "retry_after": 60},
            _text("backup-cred-ok"),
            {"type": "status", "code": 429, "retry_after": 60},
        ],
        gateway_expected_requests=3,
    )
    app1 = cx.session(env1, label="failover")
    t1 = app1.turn("测试组内凭据 429 切换。", timeout=cx.timeout())
    t2 = app1.turn("测试全组凭据耗尽。", timeout=cx.timeout(), expected="ALL_CREDENTIALS_EXHAUSTED")
    cx.checks.add(
        "429 组内凭据切换 → backup 成功 → ALL_CREDENTIALS_EXHAUSTED 收口",
        t1.succeeded
        and "backup-cred-ok" in t1.text
        and any(m.get("code") == "RATE_LIMITED" for m in t1._msgs("stream_error"))
        and any(m.get("kind") == "switched" for m in t1._msgs("routing"))
        and "ALL_CREDENTIALS_EXHAUSTED" in t2.error_codes
        and (t2.aborted_reason or {}).get("code") == "ALL_CREDENTIALS_EXHAUSTED",
        f"t1={t1.text!r}, t2_err={t2.error_codes}",
    )
    app1.close()

    # 402 余额耗尽应发出 quota_exhausted，而不是只把回合标成失败。
    env_quota = cx.env(script_override=[{"type": "status", "code": 402}])
    app_quota = cx.session(env_quota, label="quota")
    t_quota = app_quota.turn("测试凭据余额耗尽。", timeout=cx.timeout(), expected="ALL_CREDENTIALS_EXHAUSTED")
    quota_seen = any(lib.etype(e) == "quota_exhausted" for e in app_quota.events)
    cx.checks.add(
        "402 余额耗尽发出 quota_exhausted 且回合明确收口",
        quota_seen and t_quota.terminal is not None and not t_quota.completed,
        f"quota={quota_seen}, status={t_quota.status}, errors={t_quota.error_codes}",
    )
    app_quota.close()

    # 1b) 跨组 [routing.main].fallbacks 退避 + [routing.main.complexity] 复杂度模型路由
    fb_gw = DesktopScriptedGateway(dialect="openai", script=[_text("fallback-group-ok")], strict=True,
                                     expected_requests=1)
    high_gw = DesktopScriptedGateway(dialect="openai", script=[_text("high-tier-ok")], strict=True,
                                      expected_requests=1)
    env_route = cx.env(
        script_override=[{"type": "status", "code": 429, "retry_after": 60}],
        gateway_expected_requests=1,
        extra_groups=[
            {"id": "fb", "base_url": fb_gw.base_url, "model": "fallback-1"},
            {"id": "highgrp", "base_url": high_gw.base_url, "model": "high-1"},
        ],
        extra_gateways=[fb_gw, high_gw],
        extra_toml=(
            '[routing.main]\n'
            'primary = "e2e/gateway-1"\n'
            'fallbacks = ["fb/fallback-1"]\n\n'
            '[routing.main.complexity]\n'
            'high = "highgrp/high-1"\n'
        ),
    )
    app_route = cx.session(env_route, label="routing_policy")
    try:
        t_fb = app_route.turn("测试跨组 fallback 路由。", timeout=cx.timeout())
        app_route.invoke("zhuye_set_effort", {"level": "high"})
        t_eff = app_route.turn("测试高思考复杂度路由。", timeout=cx.timeout())
        cx.checks.add(
            "跨组 [routing.main].fallbacks 退避与 [routing.main.complexity] 分级路由生效",
            t_fb.succeeded
            and "fallback-group-ok" in t_fb.text
            and len(fb_gw.requests) == 1
            and t_eff.succeeded
            and "high-tier-ok" in t_eff.text
            and len(high_gw.requests) == 1
            and high_gw.requests[0].get("model") == "high-1",
            f"fb={t_fb.text!r}, eff={t_eff.text!r}, high_reqs={len(high_gw.requests)}",
        )
    finally:
        app_route.close()

    # 2) Google Gemini wire + OpenAI Responses API wire
    env_g = cx.env(
        dialect_override="google",
        script_override=[_tool("echo", {"text": "gemini-echo-42"}), _text("Gemini 工具回路成功")],
        gateway_expected_requests=2,
    )
    app_g = cx.session(env_g, label="gemini")
    t_g = app_g.turn("测试 Google Gemini 方言。", timeout=cx.timeout())
    app_g.close()
    g_path = env_g.gateway.request_meta[0]["path"] if env_g.gateway and env_g.gateway.request_meta else ""
    g_second = json.dumps(env_g.gateway.requests[1] if env_g.gateway and len(env_g.gateway.requests) > 1 else {}, ensure_ascii=False)
    cx.checks.add(
        "Google Gemini wire: streamGenerateContent?alt=sse 与 functionResponse 工具回路",
        t_g.succeeded and "streamGenerateContent?alt=sse" in g_path and "functionResponse" in g_second,
        f"path={g_path}",
    )

    srv, th, _reqs, paths = _start_responses_api_server()
    try:
        env_r = cx.env(
            active_group="respgrp",
            extra_groups=[
                {
                    "id": "respgrp",
                    "endpoint": "openai",
                    "api_key": "rk",
                    "base_url": f"http://127.0.0.1:{srv.server_port}",
                    "model": "resp-1",
                    "responses_api": True,
                }
            ],
        )
        app_r = cx.session(env_r, label="responses")
        t_r = app_r.turn("测试 OpenAI Responses API。", timeout=cx.timeout())
        deltas = [m.get("delta") for m in t_r._msgs("tool_call_args_delta")]
        cx.checks.add(
            "OpenAI Responses API (/v1/responses) 分片聚合与工具回路通过",
            t_r.succeeded and paths == ["/v1/responses", "/v1/responses"] and len(deltas) >= 2 and "Responses 回路完成" in t_r.final_text,
            f"paths={paths}, deltas={deltas}",
        )
    finally:
        srv.shutdown()
        th.join(timeout=5)
        srv.server_close()


ROUTING_FAILOVER_DIALECTS = lib.Scenario(
    "routing_failover_and_dialects",
    "多凭据容灾（429 同组切换与耗尽收敛）+ Gemini/Responses 方言 Wire",
    _run_routing_failover_dialects,
    gateway_only=True,
    effort="low",
)


# ── 3) stream_recovery_and_cache ─────────────────────────────────────────────


def _run_stream_recovery_and_cache(cx: lib.DesktopCtx) -> None:
    reqs: list[dict] = []

    class TruncatingGateway(BaseHTTPRequestHandler):
        def do_POST(self) -> None:
            reqs.append(json.loads(self.rfile.read(int(self.headers.get("Content-Length") or "0"))))
            n = len(reqs)
            if n == 1:
                chunk = {"id": "c1", "model": "gpt-4o", "choices": [{"index": 0, "delta": {"content": "半截脏前缀"}, "finish_reason": None}]}
                body = ("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\n").encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(body) + 80))
                self.end_headers()
                self.wfile.write(body)
                self.wfile.flush()
                self.connection.shutdown(socket.SHUT_WR)
                return
            if n == 2:
                chunk = {"id": "c2", "model": "gpt-4o", "choices": [{"index": 0, "delta": {"content": "重连干净回复"}, "finish_reason": "stop"}]}
                body = ("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\ndata: [DONE]\n\n").encode("utf-8")
            elif n == 3:
                chunk = {
                    "id": "c3",
                    "model": "gpt-4o",
                    "choices": [
                        {
                            "index": 0,
                            "delta": {
                                "tool_calls": [
                                    {"index": 0, "id": "half-w", "type": "function", "function": {"name": "write", "arguments": '{"path":"ghost.txt","content":"bad"}'}}
                                ]
                            },
                            "finish_reason": None,
                        }
                    ],
                }
                body = ("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\n").encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(body) + 80))
                self.end_headers()
                self.wfile.write(body)
                self.wfile.flush()
                self.connection.shutdown(socket.SHUT_WR)
                return
            else:
                chunk = {"id": "c4", "model": "gpt-4o", "choices": [{"index": 0, "delta": {"content": "半截工具零副作用恢复"}, "finish_reason": "stop"}]}
                body = ("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\ndata: [DONE]\n\n").encode("utf-8")

            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args) -> None:
            pass

    srv = ThreadingHTTPServer(("127.0.0.1", 0), TruncatingGateway)
    th = threading.Thread(target=srv.serve_forever, daemon=True)
    th.start()
    try:
        env = cx.env(
            active_group="trunc",
            extra_groups=[{"id": "trunc", "endpoint": "openai", "api_key": "tk", "base_url": f"http://127.0.0.1:{srv.server_port}", "model": "gpt-4o"}],
        )
        app = cx.session(env, label="trunc")
        t1 = app.turn("文本流中途闪断测试。", timeout=cx.timeout())
        t2 = app.turn("工具流中途闪断测试。", timeout=cx.timeout())
        app.close()
        cx.checks.add(
            "SSE 文本半截断连发射 stream_error + agent_message_reset 并干净重试",
            t1.succeeded and bool(t1._msgs("stream_error")) and len(t1._msgs("agent_message_reset")) == 1 and t1.text == "重连干净回复",
            f"text={t1.text!r}, resets={len(t1._msgs('agent_message_reset'))}",
        )
        cx.checks.add(
            "未收尾工具流断连丢弃且工作区零副作用(ghost.txt 不存在)",
            t2.succeeded and not cx.exists(env.ws, "ghost.txt") and not t2._msgs("tool_call_end") and t2.text == "半截工具零副作用恢复",
            f"ghost={cx.exists(env.ws, 'ghost.txt')}, tool_execution_uncertain={any(lib.etype(e)=='tool_execution_uncertain' for e in t2.events)}",
        )
    finally:
        srv.shutdown()
        th.join(timeout=5)
        srv.server_close()

    # Prompt cache token usage + cache_warming 后台保温
    warm_reqs: list[dict] = []

    class WarmGateway(BaseHTTPRequestHandler):
        def do_POST(self) -> None:
            warm_reqs.append(json.loads(self.rfile.read(int(self.headers.get("Content-Length") or "0"))))
            ev1 = {"type": "message_start", "message": {"id": "w1", "model": "claude-sonnet-4", "usage": {"input_tokens": 50, "cache_creation_input_tokens": 300, "cache_read_input_tokens": 200}}}
            ev2 = {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}
            ev3 = {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "CACHE_OK"}}
            ev4 = {"type": "content_block_stop", "index": 0}
            ev5 = {"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 5}}
            ev6 = {"type": "message_stop"}
            body = "".join(f"event: {ev['type']}\ndata: {json.dumps(ev)}\n\n" for ev in (ev1, ev2, ev3, ev4, ev5, ev6)).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args) -> None:
            pass

    wsrv = ThreadingHTTPServer(("127.0.0.1", 0), WarmGateway)
    wth = threading.Thread(target=wsrv.serve_forever, daemon=True)
    wth.start()
    try:
        env_c = cx.env(
            active_group="warm",
            extra_groups=[{"id": "warm", "endpoint": "anthropic", "api_key": "wk", "base_url": f"http://127.0.0.1:{wsrv.server_port}", "model": "claude-sonnet-4"}],
            extra_toml='[cache_warming]\nenabled = true\nidle_threshold_secs = 1\n',
        )
        app_c = cx.session(env_c, label="cache")
        tc = app_c.turn("测试缓存命中计数上报。", timeout=cx.timeout())
        tcs = tc.token_counts
        cx.checks.add(
            "Anthropic cache_read / cache_creation 正确映射 token_count(cached_tokens/cache_write_tokens)",
            tc.succeeded and any((c.get("cached_tokens") or 0) == 200 and (c.get("cache_write_tokens") or 0) == 300 for c in tcs),
            f"tcs={tcs}",
        )
    finally:
        wsrv.shutdown()
        wth.join(timeout=5)
        wsrv.server_close()

    # 桌面绑定会话会固定思考强度。Anthropic 显式 thinking 不能做 1-token 保温重放，
    # 因此用默认可重放的 OpenAI 方言观察空闲保温事件。
    env_w = cx.env(
        script_override=[_text("保温探针完成。")] if cx.gateway else None,
        extra_toml="[cache_warming]\nenabled = true\nidle_threshold_secs = 1\n",
    )
    app_w = cx.session(env_w, label="warm-openai")
    t_w = app_w.turn("测试空闲保温事件。", timeout=cx.timeout())
    warmed = False
    try:
        app_w.wait_or_seen(lambda e: lib.etype(e) == "cache_warming", timeout=4.0, what="cache_warming")
        warmed = True
    except lib.WaitTimeout:
        warmed = any(lib.etype(e) == "cache_warming" for e in app_w.events)
    cx.checks.add(
        "开启 cache_warming 后空闲保温发出 cache_warming 且回合完成",
        t_w.completed and warmed,
        f"warmed={warmed}, status={t_w.status}",
    )
    app_w.close()


STREAM_RECOVERY_CACHE = lib.Scenario(
    "stream_recovery_and_cache",
    "SSE 断流锚点恢复 + 半截工具零副作用 + prompt cache tokens 上报",
    _run_stream_recovery_and_cache,
    gateway_only=True,
    effort="low",
)


SCENARIOS = [
    CONFIG_RELOAD_MODELS,
    ROUTING_FAILOVER_DIALECTS,
    STREAM_RECOVERY_CACHE,
]
