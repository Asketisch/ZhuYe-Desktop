#!/usr/bin/env python3
"""desktop_e2e_lib.py —— 桌面端无头全链路端到端测试共享库。

通过无头子进程 `desktop_ipc_bridge`（`crates/desktop-host/examples/desktop_ipc_bridge`）
驱动纯 Rust 宿主机生产服务（`zhuye_desktop_host::services`）与事件前向器（`zhuye_event` /
`zhuye_session_event` / `zhuye_event_gap`），实现不依赖 GUI 窗口的全链路自动化测试。

双轨模式（与上游 `zhuye-agent/tests/live/cli_e2e_lib.py` 同口径）：
- 网关轨（`ZHUYE_E2E_GATEWAY=1`）：复用上游共享假 provider
  （`zhuye-agent/tests/functional/gateway.py` 的 `ScriptedGateway`），并由桌面
  子类 `DesktopScriptedGateway` 默认打开严格请求校验；真实 reqwest HTTP/SSE
  wire + OpenAI/Anthropic/Google 多方言，零 token、离线确定性；
- 真模型轨（`ZHUYE_LIVE=1`）：连接 `desktop_e2e.toml` 配置的真实外部端点。
"""

from __future__ import annotations

import glob
import json
import os
import queue
import re
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import threading
import time
import tomllib
from typing import Any, Callable

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
UPSTREAM_ROOT = os.path.join(REPO_ROOT, "zhuye-agent")

# 结构性错误码：出现即视为引擎已主动收口，等待循环提前结束。
FATAL_CODES = frozenset(
    {
        "compact_rapid_refill",
        "compact_rapid_refill_window_full",
        "compact_unavailable_window_full",
        "invalid_submission",
        "prompt_rejected",
    }
)

TURN_TERMINAL = ("turn_complete", "turn_aborted")

_SCALAR_KEYS = (
    "BASE_URL",
    "API_KEY",
    "MODEL",
    "ENDPOINT",
    "CONTEXT_WINDOW",
    "EFFORT",
    "PHASE_TIMEOUT",
    "EXPECT_ARTIFACT",
    "EXPECT_COMMIT",
)


# ── 配置加载与环境变量覆盖 ─────────────────────────────────────────────────


def scalars(cfg: dict) -> dict[str, str]:
    """把 TOML 的端点 / 运行参数 / 任务期望摊平成字符串字典。"""
    ep = cfg.get("endpoint") or {}
    run = cfg.get("run") or {}
    task = cfg.get("task") or {}
    return {
        "BASE_URL": str(ep.get("base_url") or ""),
        "API_KEY": str(ep.get("api_key") or ""),
        "MODEL": str(ep.get("model") or ""),
        "ENDPOINT": str(ep.get("endpoint") or "openai"),
        "CONTEXT_WINDOW": str(ep.get("context_window") or ""),
        "EFFORT": str(run.get("effort") or "xhigh"),
        "PHASE_TIMEOUT": str(run.get("phase_timeout") or 1200),
        "EXPECT_ARTIFACT": str(task.get("expect_artifact") or ""),
        "EXPECT_COMMIT": str(task.get("expect_commit_subject") or ""),
    }


def load_config(toml_path: str, env: dict | None = None) -> dict:
    """读取测试配置并应用字段级 `ZHUYE_E2E_*` 环境变量覆盖（环境变量优先）。"""
    with open(toml_path, "rb") as f:
        cfg = tomllib.load(f)
    env = os.environ if env is None else env
    flat = scalars(cfg)
    for key in _SCALAR_KEYS:
        override = env.get(f"ZHUYE_E2E_{key}")
        if override:
            flat[key] = override
    cfg["_scalars"] = flat
    return cfg


def engine_config_toml(
    scalars_: dict,
    *,
    window: int | None = None,
    plugins: list[str] | None = None,
    disabled_plugins: list[str] | None = None,
    disallowed_tools: list[str] | None = None,
    extra_toml: str = "",
    model_windows: dict | None = None,
    max_iterations: int | None = None,
    endpoint_override: dict | None = None,
    credentials: list[dict] | None = None,
    responses_api: bool = False,
    extra_groups: list[dict] | None = None,
    active_group: str = "e2e",
) -> str:
    """生成隔离 HOME 的引擎配置（`[[model_group]]` 新格式，与桌面 schema 同源）。"""
    q = json.dumps
    endpoint = {**scalars_, **(endpoint_override or {})}
    scalars_ = {**scalars_, **endpoint}
    model = scalars_.get("MODEL", "")
    window = (
        window
        if window is not None
        else (int(scalars_["CONTEXT_WINDOW"]) if scalars_.get("CONTEXT_WINDOW", "").isdigit() else None)
    )
    plugins = plugins if plugins is not None else []
    disabled_plugins = disabled_plugins if disabled_plugins is not None else []
    lines = [
        "# 由 desktop_e2e 套件生成 —— 桌面端无头全链路演练隔离引擎配置。",
        "[active]",
        f"group = {q(active_group)}",
        *([f"max_iterations = {int(max_iterations)}"] if max_iterations else []),
        *(
            ["disallowed_tools = [" + ", ".join(q(t) for t in disallowed_tools) + "]"]
            if disallowed_tools
            else []
        ),
        "",
        "[[model_group]]",
        'id = "e2e"',
        f"endpoint = {q(scalars_.get('ENDPOINT') or 'openai')}",
        f"api_key = {q(scalars_.get('API_KEY', ''))}",
        f"base_url = {q(scalars_.get('BASE_URL', ''))}",
        "timeout_secs = 60",
        f"model = {q(model)}",
        f"responses_api = {'true' if responses_api else 'false'}",
    ]
    if credentials:
        lines.append("")
        for cred in credentials:
            lines += [
                "[[model_group.credentials]]",
                f"label = {q(cred['label'])}",
                f"api_key = {q(cred.get('api_key', ''))}",
                f"base_url = {q(cred.get('base_url', scalars_.get('BASE_URL', '')))}",
                *([f"model = {q(cred['model'])}"] if "model" in cred else []),
                "",
            ]
    else:
        lines += ["credentials = []", ""]

    for grp in extra_groups or []:
        lines += [
            "[[model_group]]",
            f"id = {q(grp['id'])}",
            f"endpoint = {q(grp.get('endpoint', 'openai'))}",
            f"api_key = {q(grp.get('api_key', ''))}",
            f"base_url = {q(grp['base_url'])}",
            f"timeout_secs = {int(grp.get('timeout_secs', 60))}",
            f"model = {q(grp.get('model', 'fallback-1'))}",
            f"responses_api = {'true' if grp.get('responses_api') else 'false'}",
            "credentials = []",
            "",
        ]

    entries: dict[str, int] = {}
    if window is not None and model:
        entries[model] = int(window)
        if "/" not in model:
            entries[f"e2e/{model}"] = int(window)
    for spec, w in (model_windows or {}).items():
        entries[spec] = int(w)
    if entries:
        lines += ["[context_windows.entries]"]
        lines += [f"{q(spec)} = {w}" for spec, w in sorted(entries.items())]
        lines += [""]
    lines += [
        "[sandbox]",
        "os_level = true",
        "writable_dirs = []",
        "allow_network = true",
        "",
        "[plugins]",
        "enabled_plugins = [" + ", ".join(q(p) for p in plugins) + "]",
        "disabled_plugins = [" + ", ".join(q(p) for p in disabled_plugins) + "]",
        "",
    ]
    if extra_toml:
        lines += [extra_toml.rstrip("\n"), ""]
    return "\n".join(lines)


# ── 隔离环境与磁盘观测口 ────────────────────────────────────────────────────


class DesktopEnv:
    """单个场景的隔离环境：假 HOME + 引擎配置 + 独立工作区 + 本地网关。"""

    def __init__(
        self,
        work: str,
        home: str,
        ws: str,
        tmpdir: str,
        proc_env: dict[str, str],
        gateway=None,
        extra_gateways: list | None = None,
    ):
        self.work = work
        self.home = home
        self.ws = ws
        self.tmpdir = tmpdir
        # 自定义 `$ZHUYE_HOME` 时，落盘探测必须跟进程环境走，不能退回默认 `~/.zhuye`。
        self.zhuye_home = proc_env.get("ZHUYE_HOME") or os.path.join(home, ".zhuye")
        self.proc_env = proc_env
        self.gateway = gateway
        self.extra_gateways = list(extra_gateways or [])

    def rollout_files(self, session_id: str) -> list[str]:
        if not session_id or not re.fullmatch(r'[a-zA-Z0-9_-]+', session_id):
            raise ValueError('缺少明确会话 ID')
        paths = []
        for path in (Path(self.zhuye_home) / 'sessions').rglob('*.jsonl'):
            match = re.fullmatch(rf'{re.escape(session_id)}(?:\.([1-9][0-9]*))?', path.stem)
            if match:
                paths.append((str(path.parent), -int(match[1] or 0), str(path)))
        return [p for _, _, p in sorted(paths)]

    def rollout_records(self, session_id: str) -> list[dict]:
        out: list[dict] = []
        for path in self.rollout_files(session_id):
            with open(path, encoding="utf-8") as f:
                for line in f:
                    line = line.strip()
                    if line:
                        try:
                            out.append(json.loads(line))
                        except json.JSONDecodeError as exc:
                            raise ValueError(f'会话分片损坏 {Path(path).name}，已读 {len(out)} 条') from exc
        return out

    def rollout_text(self, session_id: str) -> str:
        """rollout 全文（用于观测转向/续作注入留痕）。"""
        return "\n".join(json.dumps(r, ensure_ascii=False) for r in self.rollout_records(session_id))

    def span_events(self, event: str) -> list[dict]:
        """读取 span 日志中指定 event 的全部记录（如 goal.turn.verified）。"""
        out: list[dict] = []
        for path in sorted(glob.glob(os.path.join(self.zhuye_home, "traces", "log", "*.jsonl"))):
            with open(path, encoding="utf-8") as f:
                for line in f:
                    line = line.strip()
                    if not line:
                        continue
                    try:
                        rec = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    if rec.get("event") == event:
                        out.append(rec)
        return out

    def model_io_requests(self, session_id: str) -> list[dict]:
        """读取 model-io trace 中某会话的全部请求记录。"""
        candidates = sorted(
            glob.glob(os.path.join(self.zhuye_home, "traces", "model-io", f"*{session_id}*.jsonl"))
        )
        out: list[dict] = []
        for path in candidates:
            with open(path, encoding="utf-8") as f:
                for line in f:
                    line = line.strip()
                    if line:
                        try:
                            out.append(json.loads(line))
                        except json.JSONDecodeError:
                            pass
        return out


def make_env(
    work: str,
    cfg: dict,
    *,
    window: int | None = None,
    plugins: list[str] | None = None,
    disabled_plugins: list[str] | None = None,
    disallowed_tools: list[str] | None = None,
    extra_toml: str = "",
    env_extra: dict[str, str] | None = None,
    model_windows: dict | None = None,
    max_iterations: int | None = None,
    gateway_script: list[dict] | None = None,
    gateway_router=None,
    gateway_dialect: str = "openai",
    gateway_usage: dict | None = None,
    gateway_model: str = "gateway-1",
    credentials: list[dict] | None = None,
    responses_api: bool = False,
    extra_groups: list[dict] | None = None,
    extra_gateways: list | None = None,
    raw_config_toml: str | None = None,
    active_group: str = "e2e",
    gateway_window: int | None = None,
    zhuye_home_override: str | None = None,
    gateway_expected_requests: int | None = None,
    gateway_allow_no_requests: bool = False,
    gateway_max_repeat: int = 8,
) -> DesktopEnv:
    """构造完全隔离的桌面场景环境。"""
    home = os.path.join(work, "home")
    ws = os.path.join(work, "ws")
    tmpdir = os.path.join(work, "tmp")
    # 默认落在隔离 HOME 下；场景可显式指定自定义 $ZHUYE_HOME 以验证路径覆盖。
    zhuye_home = zhuye_home_override or os.path.join(home, ".zhuye")
    # 自定义 `$ZHUYE_HOME` 时也要创建隔离 HOME，后续才会写入 `.gitconfig`。
    os.makedirs(home, exist_ok=True)
    os.makedirs(zhuye_home, exist_ok=True)
    os.makedirs(ws, exist_ok=True)
    os.makedirs(tmpdir, exist_ok=True)
    scalars_ = cfg["_scalars"]

    gateway = None
    endpoint_override = None
    if gateway_script is not None or gateway_router is not None:
        from desktop_gateway import DesktopScriptedGateway

        gateway = DesktopScriptedGateway(
            dialect=gateway_dialect,
            script=gateway_script or [],
            usage=gateway_usage,
            router=gateway_router,
            strict=True,
            # 引擎 `window` 只写入 context_windows 以触发压缩。现有 compact
            # 场景里，引擎在摘要前后仍会发出超过该窗口的主回合请求；若把它
            # 直接当成假网关硬拒绝阈值，会把合法压缩流量判成 400。
            # 需要网关硬校验窗口时，由场景显式传入 gateway_window。
            context_window=gateway_window,
            max_repeat=gateway_max_repeat,
            expected_requests=gateway_expected_requests,
            allow_no_requests=gateway_allow_no_requests,
        )
        endpoint_override = {
            "BASE_URL": gateway.base_url,
            "ENDPOINT": gateway_dialect,
            "API_KEY": "",
            "MODEL": gateway_model,
        }
        if credentials:
            credentials = [
                {**c, "base_url": c.get("base_url") or gateway.base_url}
                for c in credentials
            ]
        # 附加模型组未写 base_url 时默认指向本场景假网关，便于热切组回归。
        if extra_groups:
            extra_groups = [
                {**g, "base_url": g.get("base_url") or gateway.base_url}
                for g in extra_groups
            ]

    config_content = (
        raw_config_toml
        if raw_config_toml is not None
        else engine_config_toml(
            scalars_,
            window=window,
            plugins=plugins,
            disabled_plugins=disabled_plugins,
            disallowed_tools=disallowed_tools,
            extra_toml=extra_toml,
            model_windows=model_windows,
            max_iterations=max_iterations,
            endpoint_override=endpoint_override,
            credentials=credentials,
            responses_api=responses_api,
            extra_groups=extra_groups,
            active_group=active_group,
        )
    )
    with open(os.path.join(zhuye_home, "config.toml"), "w", encoding="utf-8") as f:
        f.write(config_content)

    gitconfig_path = os.path.join(home, ".gitconfig")
    with open(gitconfig_path, "w", encoding="utf-8") as f:
        f.write(
            "[init]\n"
            "    defaultBranch = main\n"
            "[user]\n"
            "    name = zhuye-desktop-e2e\n"
            "    email = zhuye-desktop-e2e@example.invalid\n"
            "[commit]\n"
            "    gpgsign = false\n"
        )
    npmrc_path = os.path.join(home, ".npmrc")
    with open(npmrc_path, "w", encoding="utf-8") as f:
        f.write(
            f"offline=true\nregistry=http://127.0.0.1:9/\ncache={os.path.join(home, '.npm')}\n"
        )

    # 只保留启动所需的系统变量，避免透传凭据、代理、Git 和客户端配置。
    proc_env = {k: v for k, v in os.environ.items() if k.upper() in {
        'PATH', 'LANG', 'LC_ALL', 'LC_CTYPE', 'TERM', 'SHELL', 'SYSTEMROOT', 'WINDIR',
        'PATHEXT', 'COMSPEC', 'SYSTEMDRIVE', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE',
    }}
    proc_env.update(TMP=tmpdir, TEMP=tmpdir, PYTHONDONTWRITEBYTECODE='1',
                    ZHUYE_BRIDGE_SCOPED='1', GIT_TERMINAL_PROMPT='0')
    for key in ('CONFIG', 'CACHE', 'DATA', 'STATE'):
        proc_env[f'XDG_{key}_HOME'] = os.path.join(home, '.' + key.lower())
    proc_env["HOME"] = home
    proc_env["USERPROFILE"] = home
    proc_env["APPDATA"] = os.path.join(home, "AppData", "Roaming")
    proc_env["LOCALAPPDATA"] = os.path.join(home, "AppData", "Local")
    proc_env["ZHUYE_HOME"] = zhuye_home
    proc_env["TMPDIR"] = tmpdir
    proc_env["GIT_CONFIG_GLOBAL"] = gitconfig_path
    proc_env["GIT_CONFIG_NOSYSTEM"] = "1"
    proc_env["npm_config_offline"] = "true"
    proc_env["NPM_CONFIG_OFFLINE"] = "true"
    proc_env["npm_config_cache"] = os.path.join(home, ".npm")
    proc_env["NPM_CONFIG_CACHE"] = os.path.join(home, ".npm")
    proc_env["npm_config_registry"] = "http://127.0.0.1:9/"
    proc_env["NPM_CONFIG_REGISTRY"] = "http://127.0.0.1:9/"

    if gateway is not None:
        # 关闭后台 models.dev 联网刷新，保证网关轨 100% 离线确定性。
        # 注意不强写 ZHUYE_MODEL，以便 `zhuye_set_model` / `zhuye_save_config` 热切测试生效。
        proc_env["ZHUYE_MODELS_DEV_REFRESH"] = "0"
    if env_extra:
        proc_env.update(env_extra)
    return DesktopEnv(work, home, ws, tmpdir, proc_env, gateway, extra_gateways)


# ── 检查报告 ────────────────────────────────────────────────────────────────


from desktop_results import Checks


# ── 异常与事件观测原语 ──────────────────────────────────────────────────────


class WaitTimeout(Exception):
    """等待协议事件超时。"""


class BridgeDied(Exception):
    """desktop_ipc_bridge 进程提前退出。"""


class IpcError(Exception):
    """Tauri 命令返回结构化错误。"""

    def __init__(self, cmd: str, error: Any):
        self.cmd = cmd
        self.error = error
        msg = error.get("msg") if isinstance(error, dict) else str(error)
        super().__init__(f"{cmd} failed: {msg}")


class UpstreamSkipped(Exception):
    """真模型轨道下遇到限流/地区门/配额耗尽（环境态，非产品缺陷）。"""


def _msg(evt: dict) -> dict:
    return evt.get("msg") or {}


def etype(evt: dict) -> str:
    return _msg(evt).get("type") or ""


def tool_output_text(evt: dict) -> str:
    """tool_call_end 输出全文拼接。"""
    out = _msg(evt).get("output") or {}
    parts = []
    for block in out.get("content") or []:
        if isinstance(block, dict) and block.get("type") == "text":
            parts.append(block.get("text") or "")
    return "".join(parts)


def tool_calls_by_name(events, tool_name: str) -> list[dict]:
    """按工具名提取成对的工具调用（begin / end 通过 call_id 匹配）。"""
    if hasattr(events, "events"):
        events = events.events
    begins: dict[str, dict] = {}
    out: list[dict] = []
    for evt in events:
        m = _msg(evt)
        t = m.get("type")
        if t == "tool_call_begin":
            cid = m.get("call_id")
            if cid:
                begins[cid] = m
        elif t == "tool_call_end":
            cid = m.get("call_id")
            begin = begins.get(cid)
            if begin is None or begin.get("tool_name") != tool_name:
                continue
            out.append(
                {
                    "call_id": cid,
                    "args": begin.get("args") if begin.get("args") is not None else m.get("args"),
                    "end": m,
                    "text": tool_output_text(evt),
                    "is_error": bool(m.get("is_error")),
                }
            )
    return out


def classify_upstream_error(code: str, message: str) -> str | None:
    """识别上游限流 / 地区门 / 凭据耗尽等环境态错误。"""
    hay = f"{code} {message}".lower()
    if (
        code.upper() == "RATE_LIMITED"
        or "429" in hay
        or "rate_limit" in hay
        or "rate limit" in hay
        or "quota" in hay
        or "free usage limit" in hay
        or "limit_reached" in hay
    ):
        return f"上游限流({code}): {message[:120]}"
    if (
        code.upper() == "REGION_BLOCKED"
        or "not available in your country" in hay
        or "not available in your region" in hay
        or "region_blocked" in hay
    ):
        return f"上游地区限制({code}): {message[:120]}"
    if code.upper() == "ALL_CREDENTIALS_EXHAUSTED":
        return f"凭据池耗尽({code}): {message[:120]}"
    return None


class Turn:
    """单个回合及显式关联续作的事件切片与派生指标。"""

    def __init__(self, events: list[dict], sub_id: str, terminal: dict | None,
                 continuation_ids: list[str] | None = None):
        self.events = events
        self.sub_id = sub_id
        self.terminal = terminal
        self.continuation_ids = continuation_ids or []

    @property
    def completed(self) -> bool:
        return self.terminal is not None and etype(self.terminal) == "turn_complete"

    @property
    def succeeded(self) -> bool:
        # 成功以协议终态与无未完成续作为准；非终止错误通知仍可显式审计。
        return (self.terminal is not None and etype(self.terminal) == 'turn_complete'
                and self.status == 'success'
                and not _msg(self.terminal).get('has_pending_continuation', False))

    @property
    def turn_id(self):
        return _msg(self.terminal).get('turn_id') if self.terminal else None

    def expect(self, expected):
        if expected == 'any':
            if self.terminal is None:
                raise AssertionError(f'提交 {self.sub_id} 缺少终态')
            return self
        if expected == 'success':
            ok = self.succeeded
        elif expected in ('max_iterations', 'stopped', 'token_budget_exceeded'):
            ok = self.status == expected and not _msg(self.terminal).get('has_pending_continuation')
        else:
            reason = self.aborted_reason
            code = reason.get('code') if isinstance(reason, dict) else None
            rtype = reason.get('type') if isinstance(reason, dict) else None
            ok = (self.terminal is not None and etype(self.terminal) == 'turn_aborted'
                  and (expected == 'aborted' or expected in (code, rtype)))
        if not ok:
            raise AssertionError(f'提交 {self.sub_id} 终态应为 {expected}，实际 {self.status}，错误 {self.error_codes}，中止 {self.aborted_reason}')
        return self

    @property
    def status(self) -> str | None:
        if self.completed:
            return _msg(self.terminal).get("status")
        return None

    @property
    def aborted_reason(self) -> dict | None:
        if self.terminal is None or self.completed:
            return None
        return _msg(self.terminal).get("reason")

    @property
    def error_codes(self) -> list[str]:
        return [m.get("code") or "" for m in self._msgs("error")]

    @property
    def text(self) -> str:
        return self._text(final_only=False)

    @property
    def final_text(self) -> str:
        return self._text(final_only=True)

    def _text(self, final_only: bool = False) -> str:
        buf: list[str] = []
        for evt in self.events:
            m = _msg(evt)
            t = m.get("type")
            if t == "tool_call_end" and final_only:
                buf = []
            elif t == "agent_message_reset":
                buf = []
            elif t == "agent_message_delta":
                buf.append(m.get("delta") or "")
            elif t == "agent_message":
                if "text" in m:
                    buf.append(m.get("text") or "")
                else:
                    for block in m.get("content") or []:
                        if isinstance(block, dict) and block.get("type") == "text":
                            buf.append(block.get("text") or "")
        return "".join(buf)

    @property
    def thinking_chars(self) -> int:
        return sum(len(m.get("delta") or "") for m in self._msgs("thinking_delta"))

    @property
    def tool_names(self) -> list[str]:
        return [m.get("tool_name") or "" for m in self._msgs("tool_call_begin")]

    def tool_results(self) -> list[dict]:
        out = []
        for evt in self.events:
            if etype(evt) == "tool_call_end":
                m = _msg(evt)
                res = m.get("output") or {}
                out.append(
                    {
                        "call_id": m.get("call_id"),
                        "is_error": bool(res.get("is_error")),
                        "text": tool_output_text(evt),
                    }
                )
        return out

    @property
    def compactions(self) -> list[dict]:
        return [m for m in self._msgs("context_compacted") if m.get("strategy") != "noop"]

    @property
    def token_counts(self) -> list[dict]:
        return [
            {
                k: m.get(k)
                for k in ("input_tokens", "output_tokens", "cached_tokens", "cache_write_tokens", "total_tokens")
            }
            for m in self._msgs("token_count")
            if not m.get("turn_total")
        ]

    @property
    def inputs(self) -> list[int]:
        return [tc["input_tokens"] or 0 for tc in self.token_counts]

    def _msgs(self, *types: str) -> list[dict]:
        return [_msg(e) for e in self.events if etype(e) in types]


# ── 无头桌面宿主驱动（DesktopApp）────────────────────────────────────────────


class DesktopApp:
    """驱动无头 `desktop_ipc_bridge` 子进程的客户端（模拟真实前端 IPC 交互）。"""

    def __init__(
        self,
        bridge_bin: str,
        env: DesktopEnv,
        *,
        events_path: str | None = None,
        bg_events_path: str | None = None,
        stderr_path: str | None = None,
        label: str = "main",
        gateway_mode: bool = False,
        default_timeout: float = 1200.0,
    ):
        self.bridge_bin = bridge_bin
        self.env = env
        self.events_path = events_path
        self.bg_events_path = bg_events_path
        self.stderr_path = stderr_path
        self.label = label
        self.gateway_mode = gateway_mode
        self.default_timeout = default_timeout

        self.proc: subprocess.Popen | None = None
        self.ready_info: dict | None = None
        self.session_id: str | None = None
        self.model: str | None = None
        self.bind_info: dict | None = None

        self.events: list[dict] = []
        self.bg_events: list[dict] = []
        self.gap_events: list[dict] = []
        self.scoped = []
        self._changed = threading.Condition()
        self._wait_pos = 0
        self._submissions = {}
        self._ended = set()
        self._faults = []
        self._closing = False
        self._ready_ok = False
        self._reader = None
        self._answers = set()
        self._claimed_interactions = set()

        self._q: queue.Queue = queue.Queue()
        self._bg_q: queue.Queue = queue.Queue()
        self._resp_lock = threading.Lock()
        self._pending_resp: dict[str, tuple[threading.Event, dict]] = {}
        self._seq = 0
        self._write_lock = threading.Lock()
        self._events_file = None
        self._bg_events_file = None
        self._stderr_file = None

    def __enter__(self) -> "DesktopApp":
        return self.start()

    def __exit__(self, *exc) -> None:
        self.close()

    def _scoped_enabled(self) -> bool:
        """桥是否启用作用域事件转发。

        桥只在设置 ZHUYE_BRIDGE_SCOPED 时提供 __flush_scoped 命令，未启用时调用会被
        判为失败。ready 帧自报该能力，驱动据此决定是否排空，避免把「能力未开启」
        误报成驱动故障（例如 Windows SSH 验收用的就是未启用作用域的桥）。
        """
        return bool((getattr(self, 'ready_info', None) or {}).get('scoped'))

    def start(self) -> "DesktopApp":
        if self.events_path:
            self._events_file = open(self.events_path, "a", encoding="utf-8")
        if self.bg_events_path:
            self._bg_events_file = open(self.bg_events_path, "a", encoding="utf-8")
        if self.stderr_path and self.gateway_mode:
            self._stderr_file = open(self.stderr_path, "a", encoding="utf-8")

        self.proc = subprocess.Popen(
            [self.bridge_bin],
            cwd=self.env.ws,
            env=self.env.proc_env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self._stderr_file or subprocess.DEVNULL,
            # bridge 帧恒为 UTF-8；显式声明避免 Windows 本地编码（cp1252）解码多字节中文崩溃泵线程
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        assert self.proc.stdout is not None
        # 首行必须为 Ready 帧。
        ready_deadline = time.monotonic() + 60.0
        ready_line = self.proc.stdout.readline().strip()
        if not ready_line:
            raise BridgeDied("desktop_ipc_bridge 启动后未输出 ready 帧")
        msg = json.loads(ready_line)
        if msg.get("kind") != "ready":
            raise BridgeDied(f"期望 ready 帧，实得: {ready_line[:200]}")
        if time.monotonic() > ready_deadline:
            raise WaitTimeout("等待 bridge ready 超时")
        self.ready_info = msg
        self.model = msg.get("model")

        self._ready_ok = bool(msg.get("ready"))
        if not self._ready_ok:
            # 非法配置等显式失败场景：桥发送 ready=false 后即退出，不再等待作用域排空。
            self._closing = True
        self._reader = threading.Thread(target=self._pump, daemon=True)
        self._reader.start()
        if not self._ready_ok:
            return self
        if self._scoped_enabled():
            self.invoke('__flush_scoped', timeout=5)
        return self

    def _pump(self) -> None:
        assert self.proc is not None and self.proc.stdout is not None
        try:
            for line in self.proc.stdout:
                line = line.strip()
                if not line:
                    continue
                try:
                    msg = json.loads(line)
                except json.JSONDecodeError:
                    self._faults.append('桥输出不是合法 JSON')
                    continue
                kind = msg.get("kind")
                if kind == "response":
                    req_id = str(msg.get("id") or "")
                    with self._resp_lock:
                        slot = self._pending_resp.get(req_id)
                        if slot is not None:
                            ev, box = slot
                            box["payload"] = msg
                            ev.set()
                elif kind == "event":
                    ch = msg.get("channel")
                    payload = msg.get("payload")
                    if ch == 'zhuye_scoped_event':
                        self._observe(payload)
                    elif ch == "zhuye_event" and isinstance(payload, dict):
                        self.events.append(payload)
                        if self._events_file:
                            self._events_file.write(json.dumps(self._summary(payload)) + "\n")
                            self._events_file.flush()
                        self._q.put(payload)
                    elif ch == "zhuye_session_event" and isinstance(payload, dict):
                        self.bg_events.append(payload)
                        if self._bg_events_file:
                            self._bg_events_file.write(json.dumps(self._summary(payload['event'])) + "\n")
                            self._bg_events_file.flush()
                        self._bg_q.put(payload)
                    elif ch == "zhuye_event_gap" and isinstance(payload, dict):
                        self.gap_events.append(payload)
                        self._faults.append('桥发生事件缺口')
                else:
                    self._faults.append('未知桥帧')
        except Exception as exc:
            self._faults.append(f'事件读取异常 {type(exc).__name__}')
        finally:
            with self._changed:
                if not self._closing:
                    self._faults.append('桥提前退出')
                self._changed.notify_all()
            with self._resp_lock:
                for ev, box in self._pending_resp.values():
                    if "payload" not in box:
                        box["eof"] = True
                        ev.set()
            self._q.put(None)
            self._bg_q.put(None)

    @staticmethod
    def _summary(event):
        return {'type': etype(event), 'id': event.get('id'),
                **{k: _msg(event)[k] for k in ('turn_id', 'request_id', 'call_id', 'status') if k in _msg(event)}}

    def _observe(self, payload):
        evt = payload['event']
        sid = payload['session_id']
        key = (sid, evt['id'])
        with self._changed:
            if etype(evt) in TURN_TERMINAL:
                identity = (*key, _msg(evt).get('turn_id'))
                if not identity[-1] or identity in self._ended:
                    self._faults.append('缺少轮次 ID 或重复终态')
                self._ended.add(identity)
            if etype(evt) == 'error' and key[1] and any(x[:2] == key for x in self._ended):
                self._faults.append('收尾后收到同一提交的错误')
            self.scoped.append((sid, evt))
            self._changed.notify_all()

    def _next_req_id(self, prefix: str = "ipc") -> str:
        with self._resp_lock:
            self._seq += 1
            return f"e2e-{prefix}-{self._seq}"

    # ── 真实 IPC 命令调用 ──────────────────────────────────────────────────

    def invoke_raw(
        self, cmd: str, args: dict[str, Any] | None = None, timeout: float = 60.0
    ) -> tuple[bool, Any]:
        """调用任意真实 Tauri 命令，返回 `(ok, result_or_error)`。"""
        if not self.proc or not self.proc.stdin:
            raise BridgeDied("desktop_ipc_bridge 未启动或已关闭")
        req_id = self._next_req_id("cmd")
        ev = threading.Event()
        box: dict[str, Any] = {}
        with self._resp_lock:
            self._pending_resp[req_id] = (ev, box)
        req_line = json.dumps({"id": req_id, "cmd": cmd, "args": args or {}}, ensure_ascii=False)
        try:
            with self._write_lock:
                self.proc.stdin.write(req_line + "\n")
                self.proc.stdin.flush()
        except (BrokenPipeError, OSError) as e:
            with self._resp_lock:
                self._pending_resp.pop(req_id, None)
            raise BridgeDied(f"写入 {cmd} 失败: {e}") from e

        if not ev.wait(timeout=timeout):
            with self._resp_lock:
                self._pending_resp.pop(req_id, None)
            raise WaitTimeout(f"等待 IPC 命令 `{cmd}` 响应超时 ({timeout:.0f}s)")
        with self._resp_lock:
            self._pending_resp.pop(req_id, None)
        if box.get("eof"):
            raise BridgeDied(f"等待 IPC 命令 `{cmd}` 期间桥接进程退出")
        resp = box["payload"]
        if resp.get("ok"):
            if cmd == 'zhuye_bind_session':
                self.session_id = args['id']
                self.bind_info = resp.get('result')
            elif cmd == 'zhuye_remote_bind':
                self.session_id = args['sid']
            elif cmd == 'zhuye_remote_resume':
                self.session_id = resp['result']
            return True, resp.get("result")
        return False, resp.get("error")

    def invoke(self, cmd: str, args: dict[str, Any] | None = None, timeout: float = 60.0) -> Any:
        """调用真实 Tauri 命令；若返回 Err 则抛出 `IpcError`。"""
        ok, payload = self.invoke_raw(cmd, args=args, timeout=timeout)
        if not ok:
            raise IpcError(cmd, payload)
        return payload

    def invoke_err(self, cmd: str, args: dict[str, Any] | None = None, timeout: float = 60.0) -> Any:
        """调用真实 Tauri 命令并要求失败，返回错误负载。"""
        ok, payload = self.invoke_raw(cmd, args=args, timeout=timeout)
        if ok:
            raise AssertionError(f"期望 `{cmd}` 返回错误，实际成功: {payload!r}")
        return payload

    def open_session(
        self,
        *,
        resume: str | None = None,
        effort: str | None = None,
    ) -> str:
        """模拟真实前端建会话/绑会话流程：`zhuye_create_session` + `zhuye_bind_session`。"""
        sid = resume or str(self.invoke("zhuye_create_session"))
        bind_out = self.invoke("zhuye_bind_session", {"id": sid})
        self.session_id = sid
        self.bind_info = bind_out
        if effort:
            self.set_effort(effort)
        status = self.invoke("zhuye_agent_status")
        if isinstance(status, dict) and status.get("model"):
            self.model = status["model"]
        return sid

    def set_effort(self, level: str) -> Any:
        return self.invoke("zhuye_set_effort", {"level": level})

    def set_permission_mode(self, mode: str) -> str:
        return str(self.invoke("zhuye_set_permission_mode", {"mode": mode}))

    def submit_user_input(
        self,
        text: str,
        sub_id: str | None = None,
        *,
        items: list[dict] | None = None,
        thread_settings: dict | None = None,
    ) -> str:
        sub_id = sub_id or self._next_req_id("sub")
        op_payload: dict[str, Any] = {
            "type": "user_input",
            "items": items if items is not None else [{"type": "text", "text": text}],
            "thread_settings": thread_settings or {},
        }
        cursor = len(self.scoped)
        sid = self.session_id
        actual = self.invoke('zhuye_submit', {'submission': {'id': sub_id, 'op': op_payload}})
        if actual != sub_id:
            raise AssertionError('提交回执 ID 错配')
        self._submissions[sub_id] = (sid, cursor)
        return sub_id

    def prepare_and_submit(
        self,
        text: str,
        sub_id: str | None = None,
        *,
        items: list[dict] | None = None,
        thread_settings: dict | None = None,
        target_session_id: str | None = None,
        permission_mode: str | None = None,
        prompt_selection: dict | None = None,
        sync_prefs_even_if_bound: bool = False,
        pre_submit_goal: str | None = None,
    ) -> Any:
        """测试驱动：走宿主 `prepare_and_submit_turn_with_result` 预备提交。"""
        sub_id = sub_id or self._next_req_id("prep")
        payload: dict[str, Any] = {
            "submission": {
                "id": sub_id,
                "op": {
                    "type": "user_input",
                    "items": items if items is not None else [{"type": "text", "text": text}],
                    "thread_settings": thread_settings or {},
                },
            },
            "syncPrefsEvenIfBound": sync_prefs_even_if_bound,
        }
        if target_session_id:
            payload["targetSessionId"] = target_session_id
        if permission_mode:
            payload["permissionMode"] = permission_mode
        if prompt_selection is not None:
            payload["promptSelection"] = prompt_selection
        if pre_submit_goal:
            payload["preSubmitGoal"] = pre_submit_goal
        cursor = len(self.scoped)
        reply = self.invoke('zhuye_prepare_and_submit_turn', payload)
        sid = reply.get('boundSessionId') or self.session_id
        if reply.get('submissionId') != sub_id or not sid or (target_session_id and target_session_id != sid):
            raise AssertionError('预备提交回执或绑定不一致')
        self.session_id = sid
        self._submissions[sub_id] = (sid, cursor)
        return reply

    def switch_active_group(self, group_id: str) -> Any:
        """测试驱动：切换 `[active].group` 并热重载模型栈。"""
        return self.invoke("zhuye_switch_active_group", {"groupId": group_id})

    def resume_goal(self, state: dict) -> Any:
        """测试驱动：按 Goal 快照恢复可续跑目标。"""
        return self.invoke("zhuye_resume_goal", {"state": state})

    def set_workspace(self, path: str, unhide: bool | None = None) -> Any:
        """测试驱动：切换工作区（桥上已有命令，这里只做薄封装）。"""
        args: dict[str, Any] = {"path": path}
        if unhide is not None:
            args["unhide"] = unhide
        return self.invoke("zhuye_set_workspace", args)

    def remove_workspace(self, path: str) -> Any:
        """测试驱动：从最近项目列表隐藏指定工作区。"""
        return self.invoke("zhuye_remove_workspace", {"path": path})

    # ── 事件等待与自动应答 ──────────────────────────────────────────────────

    def _auto_approve(self, evt: dict) -> None:
        m = _msg(evt)
        request_id = m.get("request_id")
        if not request_id:
            return
        kind = m.get("kind") or {}
        cmd = "zhuye_hook_approval" if kind.get("type") == "hook" else "zhuye_tool_approval"
        self.invoke(cmd, {"id": request_id, "decision": "approve"})

    def scoped_events(self, sid: str | None = None) -> list[dict]:
        """返回作用域通道的事件；可按会话 ID 筛选，不读取兼容队列。"""
        return [e for s, e in self.scoped if sid is None or s == sid]

    def wait_compat(
        self,
        pred: Callable[[dict], bool],
        timeout: float,
        respond: list[Callable[["DesktopApp", dict], bool]] | None = None,
        what: str = "兼容通道条件",
        auto_approve: bool = True,
    ) -> dict:
        """只在旧兼容通道上等待，供通道对照测试独立核验。"""
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise WaitTimeout(f"等待兼容通道「{what}」超时({timeout:.0f}s)")
            try:
                evt = self._q.get(timeout=min(remaining, 1.0))
            except queue.Empty:
                if self.proc is not None and self.proc.poll() is not None and self._q.empty():
                    raise BridgeDied("desktop_ipc_bridge 进程退出")
                continue
            if evt is None:
                raise BridgeDied("desktop_ipc_bridge 兼容事件流关闭")
            if not self.gateway_mode and etype(evt) in ("error", "stream_error"):
                m = _msg(evt)
                skip_reason = classify_upstream_error(
                    str(m.get("code") or ""), str(m.get("message") or "")
                )
                if skip_reason:
                    raise UpstreamSkipped(skip_reason)
            consumed = False
            if respond:
                for handler in respond:
                    if handler(self, evt):
                        consumed = True
                        break
            if (auto_approve and not consumed and etype(evt) == "approval_request"
                    and _msg(evt).get('request_id') not in self._answers):
                self._auto_approve(evt)
            if pred(evt):
                return evt

    def wait(
        self,
        pred: Callable[[dict], bool],
        timeout: float,
        respond: list[Callable[["DesktopApp", dict], bool]] | None = None,
        what: str = "条件",
        auto_approve: bool = True,
    ) -> dict:
        """按作用域通道顺序等待；只扫描每个事件一次，避免误吃历史或其他会话事件。"""
        deadline = time.monotonic() + timeout
        while True:
            with self._changed:
                while self._wait_pos >= len(self.scoped):
                    if self._faults:
                        raise BridgeDied(self._faults[0])
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        raise WaitTimeout(f"等待「{what}」超时({timeout:.0f}s)")
                    if not self._changed.wait(remaining):
                        break
                if self._wait_pos < len(self.scoped):
                    _, evt = self.scoped[self._wait_pos]
                    self._wait_pos += 1
                else:
                    continue
            if self.proc is not None and self.proc.poll() is not None:
                raise BridgeDied("desktop_ipc_bridge 进程退出")
            # 真模型轨遇到上游限流/地区门/凭据耗尽时识别为环境态 SKIP。
            if not self.gateway_mode and etype(evt) in ("error", "stream_error"):
                m = _msg(evt)
                skip_reason = classify_upstream_error(
                    str(m.get("code") or ""),
                    str(m.get("message") or ""),
                )
                if skip_reason:
                    raise UpstreamSkipped(skip_reason)
            consumed = False
            if respond:
                for handler in respond:
                    if handler(self, evt):
                        consumed = True
                        break
            if (auto_approve and not consumed and etype(evt) == "approval_request"
                    and _msg(evt).get('request_id') not in self._answers):
                self._auto_approve(evt)
            if pred(evt):
                return evt

    def wait_or_seen(
        self,
        pred: Callable[[dict], bool],
        timeout: float = 30.0,
        respond=None,
        what: str = "条件",
    ) -> dict:
        for idx, (_, evt) in enumerate(self.scoped):
            if idx >= self._wait_pos and pred(evt):
                self._wait_pos = idx + 1
                return evt
        return self.wait(pred, timeout, respond=respond, what=what)

    def wait_background(
        self,
        pred: Callable[[dict], bool],
        timeout: float = 30.0,
        what: str = "后台会话事件",
    ) -> dict:
        for item in self.bg_events:
            if pred(item):
                return item
        deadline = time.monotonic() + timeout
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise WaitTimeout(f"等待后台「{what}」超时({timeout:.0f}s)")
            try:
                item = self._bg_q.get(timeout=min(remaining, 1.0))
            except queue.Empty:
                continue
            if item is None:
                raise BridgeDied("desktop_ipc_bridge 后台事件流关闭")
            if pred(item):
                return item

    def wait_quiet(self, quiet: float = 2.0, max_wait: float = 120.0) -> list[dict]:
        collected: list[dict] = []
        deadline = time.monotonic() + max_wait
        while time.monotonic() < deadline:
            try:
                evt = self._q.get(timeout=quiet)
            except queue.Empty:
                return collected
            if evt is None:
                raise BridgeDied("desktop_ipc_bridge 事件流关闭")
            collected.append(evt)
        raise WaitTimeout(f"{max_wait:.0f}s 内事件流未静默")

    def _timeout(self, timeout: float | None) -> float:
        if timeout is not None:
            return float(timeout)
        return float(self.default_timeout)

    def turn(
        self,
        text: str | None = None,
        *,
        items: list[dict] | None = None,
        thread_settings: dict | None = None,
        timeout: float | None = None,
        respond=None,
        sub_id: str | None = None,
        expected: str = 'success',
        auto_approve: bool = True,
    ) -> Turn:
        """经 `zhuye_submit` 投递用户输入，等 turn_started → 终态（桌面端无 serve-only 的 submission_closed）。"""
        sub_id = self.submit_user_input(text or '', sub_id=sub_id, items=items, thread_settings=thread_settings)
        return self.wait_turn_end(sub_id, timeout=timeout, respond=respond,
                                  auto_approve=auto_approve, expected=expected)

    def _is_internal_continuation_id(self, ident: str) -> bool:
        # 上游内部续跑固定带来源前缀；客户端显式提交的 ID 不在此列。
        return ident.startswith(('bg-wake-', 'goal-cont-', 'sched-'))

    def wait_turn_end(self, sub_id: str, timeout=None, respond=None, auto_approve=True,
                      expected='success') -> Turn:
        sid, cursor = self._submissions[sub_id]
        limit = time.monotonic() + self._timeout(timeout)
        events = []
        max_turns = 64
        active_id = sub_id
        turn_ids: dict[str, str] = {}
        continuation_ids: list[str] = []
        awaiting_continuation = False
        while True:
            with self._changed:
                while cursor >= len(self.scoped):
                    if self._faults:
                        raise BridgeDied(self._faults[0])
                    remaining = limit - time.monotonic()
                    if remaining <= 0:
                        phase = '后续续作' if awaiting_continuation else '轮次'
                        raise WaitTimeout(f'会话 {sid} 提交 {sub_id} 缺少{phase}启动或终态')
                    if not self._changed.wait(remaining):
                        break
                if cursor < len(self.scoped):
                    source, evt = self.scoped[cursor]
                    cursor += 1
                else:
                    continue
            kind, msg = etype(evt), _msg(evt)
            # MCP Elicitation 是宿主级全局事件（无归属会话）；仅交互请求可进入当前轮次。
            if source != sid and not (source is None and kind == 'mcp_elicitation'):
                continue
            if source is None and kind == 'mcp_elicitation':
                rid = msg.get('request_id')
                if not rid:
                    raise AssertionError('MCP Elicitation 缺少 request_id')
                with self._changed:
                    if rid in self._claimed_interactions:
                        continue
                    self._claimed_interactions.add(rid)
            ident = str(evt.get('id') or '')
            if awaiting_continuation:
                if kind == 'turn_started' and ident and ident != active_id:
                    if ident in self._submissions or not self._is_internal_continuation_id(ident):
                        raise AssertionError(f'提交 {sub_id} 待续作时出现非内部轮次 {ident}')
                    if ident in turn_ids or len(continuation_ids) + 1 >= max_turns:
                        raise AssertionError(f'提交 {sub_id} 续作标识重复或数量越界 {ident}')
                    continuation_ids.append(ident)
                    active_id = ident
                    awaiting_continuation = False
                else:
                    # 待续作期间同轮迟到事件可记录；其他来源与终态仍须拒绝。
                    if ident and ident != active_id:
                        continue
                    if kind in TURN_TERMINAL:
                        raise AssertionError(f'提交 {sub_id} 宣告待续作后收到终态 {kind}')
                    if kind != 'error':
                        continue
            if ident != active_id:
                if ident:
                    continue
                # 仅会话控制事件不携带提交标识；它们不能证明启动、内容或终态。
                if kind in (*TURN_TERMINAL, 'turn_started', 'error',
                            'agent_message_delta', 'agent_message'):
                    continue
            if kind == 'turn_started':
                if ident in turn_ids or not msg.get('turn_id') or not ident:
                    raise AssertionError('启动事件重复或缺少轮次标识')
                turn_ids[ident] = msg['turn_id']
            if kind in TURN_TERMINAL:
                if ident not in turn_ids or msg.get('turn_id') != turn_ids[ident]:
                    raise AssertionError('终态缺少对应启动事件或轮次错配')
            events.append(evt)
            if not self.gateway_mode and kind in ('error', 'stream_error'):
                skip = classify_upstream_error(msg.get('code', ''), msg.get('message', ''))
                if skip:
                    raise UpstreamSkipped(skip)
            if kind == 'error' and msg.get('code') == 'turn_stream_closed' and ident not in turn_ids:
                raise BridgeDied('未启动回合即断流 turn_stream_closed')
            handled = any(fn(self, evt) for fn in respond or ())
            if kind == 'approval_request':
                rid = msg.get('request_id')
                if not rid:
                    raise AssertionError('审批请求缺少 request_id')
                if auto_approve and not handled and rid not in self._answers:
                    self._auto_approve(evt)
                if handled or auto_approve:
                    self._answers.add(rid)
            if kind in TURN_TERMINAL:
                if self._scoped_enabled():
                    self.invoke('__flush_scoped', timeout=5)
                if self._faults:
                    raise AssertionError(self._faults[0])
                if msg.get('has_pending_continuation'):
                    if msg.get('status') != 'success':
                        raise AssertionError(f'提交 {active_id} 非成功状态却宣告待续作')
                    awaiting_continuation = True
                    continue
                turn = Turn(events, sub_id, evt, continuation_ids)
                return turn.expect(expected)

    def shutdown_agent(self, timeout: float = 20.0) -> dict | None:
        """发送真实 `zhuye_shutdown` 命令并等待 `shutdown_complete` 事件。"""
        if not self.proc:
            return None
        try:
            self.invoke("zhuye_shutdown", timeout=timeout)
            return self.wait(lambda e: etype(e) == "shutdown_complete", timeout, what="shutdown_complete")
        except (WaitTimeout, BridgeDied, IpcError):
            return None

    def kill(self) -> None:
        """强杀桥接进程（模拟异常崩溃后跨进程恢复）。"""
        proc = self.proc
        if not proc:
            return
        try:
            self._closing = True
            proc.kill()
            proc.wait(timeout=5)
        except Exception:
            pass
        self._close_handles()
        self.proc = None

    def close(self) -> None:
        proc = self.proc
        if not proc:
            return
        self._closing = True
        try:
            if proc.poll() is None and self._ready_ok:
                try:
                    if self._scoped_enabled():
                        self.invoke('__flush_scoped', timeout=3)
                    self.invoke_raw("__bridge_exit", timeout=3.0)
                except Exception:
                    self._faults.append('关闭前排空桥失败')
            if proc.stdin:
                proc.stdin.close()
        except Exception:
            pass
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()
            try:
                proc.wait(timeout=5)
            except Exception:
                pass
        self._close_handles()
        self.proc = None

    def _close_handles(self) -> None:
        if self._reader:
            self._reader.join(timeout=3)
            if self._reader.is_alive():
                self._faults.append('桥的读取线程未退出')
        for handle in (self._events_file, self._bg_events_file, self._stderr_file,
                       self.proc.stdout, self.proc.stdin):
            if handle:
                try:
                    handle.close()
                except Exception:
                    pass
        self._events_file = self._bg_events_file = self._stderr_file = None


# ── 场景与执行上下文 ────────────────────────────────────────────────────────


class Scenario:
    """桌面端无头全链路端到端场景元数据。"""

    def __init__(
        self,
        name: str,
        title: str,
        run,
        *,
        gateway_only: bool = False,
        effort: str | None = None,
        defaults: dict | None = None,
        gateway_script=None,
        gateway_router=None,
        gateway_dialect: str = "openai",
        gateway_usage: dict | None = None,
    ):
        self.name = name
        self.title = title
        self.run = run
        self.gateway_only = gateway_only
        self.effort = effort
        self.defaults = defaults or {}
        self.gateway_script = gateway_script
        self.gateway_router = gateway_router
        self.gateway_dialect = gateway_dialect
        self.gateway_usage = gateway_usage


class DesktopCtx:
    """单场景执行上下文。"""

    def __init__(
        self,
        scenario: Scenario,
        cfg: dict,
        params: dict,
        work: str,
        bridge_bin: str,
        *,
        gateway: bool = False,
    ):
        self.scenario = scenario
        self.cfg = cfg
        self.params = params
        self.work = work
        self.bridge_bin = bridge_bin
        self.gateway = gateway
        self.checks = Checks()
        self.apps: list[DesktopApp] = []
        self.envs: list[DesktopEnv] = []
        self.metrics: dict[str, Any] = {}
        self._env_seq = 0
        self._app_seq = 0
        os.makedirs(work, exist_ok=True)

    def p(self, key: str, default=None):
        return self.params.get(key, default)

    def timeout(self, default: float = 600.0) -> float:
        value = self.params.get("phase_timeout")
        if value:
            return float(value)
        if self.gateway:
            return 90.0
        return float(self.cfg["_scalars"].get("PHASE_TIMEOUT") or default)

    def effort(self) -> str:
        return str(self.params.get("effort") or self.scenario.effort or self.cfg["_scalars"]["EFFORT"])

    def env(
        self,
        *,
        extra_toml: str = "",
        env_extra: dict[str, str] | None = None,
        window: int | None = None,
        plugins: list[str] | None = None,
        disabled_plugins: list[str] | None = None,
        disallowed_tools: list[str] | None = None,
        setup=None,
        model_windows: dict | None = None,
        max_iterations: int | None = None,
        script_override: list[dict] | None = None,
        router_override=None,
        dialect_override: str | None = None,
        usage_override: dict | None = None,
        credentials: list[dict] | None = None,
        responses_api: bool = False,
        extra_groups: list[dict] | None = None,
        extra_gateways: list | None = None,
        raw_config_toml: str | None = None,
        active_group: str = "e2e",
        gateway_window: int | None = None,
        zhuye_home_override: str | None = None,
        gateway_expected_requests: int | None = None,
        gateway_allow_no_requests: bool = False,
        gateway_max_repeat: int = 8,
    ) -> DesktopEnv:
        self._env_seq += 1
        env_root = self.work if self._env_seq == 1 else os.path.join(self.work, f"env-{self._env_seq}")
        os.makedirs(env_root, exist_ok=True)
        gateway_script = None
        gateway_router = None
        if self.gateway:
            if script_override is not None:
                gateway_script = script_override
            elif self.scenario.gateway_script is not None:
                gateway_script = self.scenario.gateway_script(self.params)
            # 未声明脚本或路由时不创建空转主网关；自定义服务或显式零请求仍须在场景声明。
            gateway_router = router_override or (
                self.scenario.gateway_router(self.params)
                if callable(self.scenario.gateway_router)
                else None
            )
        env = make_env(
            env_root,
            self.cfg,
            window=window,
            plugins=plugins,
            disabled_plugins=disabled_plugins,
            disallowed_tools=disallowed_tools,
            extra_toml=extra_toml,
            env_extra=env_extra,
            model_windows=model_windows,
            max_iterations=max_iterations,
            gateway_script=gateway_script,
            gateway_router=gateway_router,
            gateway_dialect=dialect_override or self.scenario.gateway_dialect,
            gateway_usage=usage_override if usage_override is not None else self.scenario.gateway_usage,
            credentials=credentials,
            responses_api=responses_api,
            extra_groups=extra_groups,
            extra_gateways=extra_gateways,
            raw_config_toml=raw_config_toml,
            active_group=active_group,
            gateway_window=gateway_window,
            zhuye_home_override=zhuye_home_override,
            gateway_expected_requests=gateway_expected_requests,
            gateway_allow_no_requests=gateway_allow_no_requests,
            gateway_max_repeat=gateway_max_repeat,
        )
        self.envs.append(env)
        if setup:
            setup(env.ws)
        return env

    def app(
        self,
        env: DesktopEnv,
        *,
        label: str | None = None,
        open_session: bool = True,
        resume: str | None = None,
        set_effort: bool = True,
    ) -> DesktopApp:
        """启动一个无头 `desktop_ipc_bridge` 实例；默认自动建/绑会话。"""
        self._app_seq += 1
        lbl = label or f"app-{self._app_seq}"
        events_path = os.path.join(env.work, f"events-{lbl}.jsonl")
        bg_events_path = os.path.join(env.work, f"bg-events-{lbl}.jsonl")
        stderr_path = os.path.join(env.work, f"bridge-{lbl}.stderr.log")
        app = DesktopApp(
            self.bridge_bin,
            env,
            events_path=events_path,
            bg_events_path=bg_events_path,
            stderr_path=stderr_path,
            label=lbl,
            gateway_mode=self.gateway,
            default_timeout=self.timeout(),
        )
        self.apps.append(app)
        app.start()
        if open_session:
            app.open_session(resume=resume, effort=(self.effort() if set_effort else None))
        elif set_effort:
            app.set_effort(self.effort())
        return app

    # 与上游 cli_e2e_lib.Ctx.session 保持别名兼容，降低心智负担。
    def session(
        self,
        env: DesktopEnv,
        *,
        resume: str | None = None,
        label: str = "main",
        set_effort: bool = True,
    ) -> DesktopApp:
        return self.app(env, label=label, open_session=True, resume=resume, set_effort=set_effort)

    def close_all(self) -> None:
        for env in self.envs:
            for gw in [env.gateway, *env.extra_gateways]:
                if hasattr(gw, 'release'):
                    gw.release()
        for app in self.apps:
            try:
                app.close()
            except Exception as exc:
                self.checks.add('桥关闭失败', False, type(exc).__name__, kind='fixture')
            if app._faults:
                self.checks.add('桥事件完整', False, str(app._faults), kind='fixture')
        self.metrics['events'] = [[{'sid': sid, **app._summary(e)} for sid,e in app.scoped
                                   if etype(e) in (*TURN_TERMINAL, 'turn_started', 'approval_request', 'tool_call_begin', 'tool_call_end')][:256]
                                  for app in self.apps]
        self.apps = []
        for env in self.envs:
            for gw in [env.gateway, *env.extra_gateways]:
                if gw is not None:
                    try:
                        gw.close()
                    except Exception:
                        pass
        self.assert_strict_gateways_clean()
        self.envs = []

    def assert_strict_gateways_clean(self) -> None:
        """场景结束前断言所有桌面严格网关的违规记录为空。"""
        if not self.gateway:
            return
        details: list[str] = []
        consumption: list[str] = []
        ok = True
        consume_ok = True
        for env in self.envs:
            for gw in [env.gateway, *env.extra_gateways]:
                if gw is None or not hasattr(gw, "violations"):
                    continue
                if gw.violations:
                    ok = False
                    summary = (
                        gw.violation_summary()
                        if hasattr(gw, "violation_summary")
                        else str(gw.violations)
                    )
                    details.append(summary)
                if hasattr(gw, "consumption_problems"):
                    problems = gw.consumption_problems()
                    if problems:
                        consume_ok = False
                        consumption.append("; ".join(problems))
        self.checks.add(
            "严格网关违规记录为空",
            ok,
            " | ".join(details) if details else "无违规", kind="fixture",
        )
        self.checks.add(
            "网关脚本消费与显式请求计数一致",
            consume_ok,
            " | ".join(consumption) if consumption else "全部声明条目按批次消费",
            kind="fixture",
        )

    def write_file(self, ws: str, rel: str, content: str) -> str:
        path = os.path.join(ws, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(content)
        return path

    def read_file(self, ws: str, rel: str) -> str | None:
        path = os.path.join(ws, rel)
        if not os.path.exists(path):
            return None
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()

    def exists(self, ws: str, rel: str) -> bool:
        return os.path.exists(os.path.join(ws, rel))


# ── 插件/二进制隔离装配助手 ──────────────────────────────────────────────────


def find_upstream_helper_bin(name: str) -> str:
    """查找上游辅助可执行产物（插件服务 / mock_mcp_server / mock_lsp_server 等）。"""
    candidates = [
        os.path.join(REPO_ROOT, "target", "release", name),
        os.path.join(REPO_ROOT, "target", "debug", name),
        os.path.join(UPSTREAM_ROOT, "target", "release", name),
        os.path.join(UPSTREAM_ROOT, "target", "debug", name),
    ]
    for path in candidates:
        if os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    raise FileNotFoundError(f"未找到可执行二进制 {name}(已检查 {candidates})")


def _resolve_repo_plugin_dir(plugin_dir_name: str) -> str:
    """按 ZHUYE_PLUGINS_DIR → 上游 submodule 测试夹具 → 同级 ../ZhuYe-Plugins 解析插件源码目录。

    样例插件（`plugin-demo` 等）自上游 c3972f9 起不再放在 `zhuye-agent/plugins/`，而是作为
    夹具随 submodule 入库于 `tests/fixtures/plugins/`；夹具优先于兄弟插件仓，保证本机与 CI
    取同一份源码（与上游 `tests/live/cli_e2e_lib.py` 的 `stage_repo_plugin` 同源）。
    """
    candidates = []
    override = os.environ.get("ZHUYE_PLUGINS_DIR", "").strip()
    if override:
        candidates.extend([
            os.path.join(override, "plugins", plugin_dir_name),
            os.path.join(override, plugin_dir_name),
        ])
    candidates.append(os.path.join(UPSTREAM_ROOT, "tests", "fixtures", "plugins", plugin_dir_name))
    candidates.append(os.path.join(os.path.dirname(REPO_ROOT), "ZhuYe-Plugins", "plugins", plugin_dir_name))
    for cand in candidates:
        if os.path.isdir(cand):
            return cand
    raise FileNotFoundError(
        f"未找到插件目录 {plugin_dir_name}（已查找: {candidates}；可设置 ZHUYE_PLUGINS_DIR 指向 ZhuYe-Plugins）"
    )


def stage_repo_plugin(
    app: DesktopApp,
    env: DesktopEnv,
    plugin_dir_name: str,
    bins: list[str] | None = None,
    *,
    marketplace: str = "local",
    scope: str = "user",
) -> tuple[bool, str, str]:
    """把上游 submodule 夹具（或 ZhuYe-Plugins）中的 `<plugin_dir_name>` 拷入隔离目录并安装。"""
    src_dir = _resolve_repo_plugin_dir(plugin_dir_name)
    staged_dir = os.path.join(env.work, f"staged-{plugin_dir_name}")
    if os.path.exists(staged_dir):
        shutil.rmtree(staged_dir)
    shutil.copytree(src_dir, staged_dir)
    if bins:
        bin_dir = os.path.join(staged_dir, "bin")
        os.makedirs(bin_dir, exist_ok=True)
        for bin_name in bins:
            src_bin = find_upstream_helper_bin(bin_name)
            tmp_dst = os.path.join(bin_dir, f".{bin_name}.tmp")
            dst_bin = os.path.join(bin_dir, bin_name)
            shutil.copy2(src_bin, tmp_dst)
            os.chmod(tmp_dst, os.stat(tmp_dst).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
            os.replace(tmp_dst, dst_bin)
    ok, res = app.invoke_raw(
        "zhuye_install_plugin",
        {"path": staged_dir, "marketplace": marketplace, "scope": scope},
        timeout=60.0,
    )
    return ok, staged_dir, f"ok={ok}, res={str(res)[:160]}"


# ── 桌面 IPC 自动应答器（全走真实 zhuye_* 命令）────────────────────────────────


def on_approval(
    decision: str = "approve",
    reason: str = "e2e 拒绝",
    log: list | None = None,
    edited_args: dict | None = None,
):
    """approval_request → zhuye_tool_approval / zhuye_hook_approval。"""
    seen: set[str] = set()

    def handler(app: DesktopApp, evt: dict) -> bool:
        if etype(evt) != "approval_request":
            return False
        m = _msg(evt)
        request_id = m.get("request_id")
        if not request_id or request_id in seen:
            return True
        seen.add(request_id)
        if decision in ("approve", "approve_for_session"):
            op_decision: object = decision
        elif decision == "approve_edited":
            op_decision = {"approve_edited": {"edited_args": edited_args or {}}}
        elif decision == "reject_for_session":
            op_decision = {"reject_for_session": {"reason": reason}}
        else:
            op_decision = {"deny": {"reason": reason}}
        kind = m.get("kind") or {}
        cmd = "zhuye_hook_approval" if kind.get("type") == "hook" else "zhuye_tool_approval"
        app.invoke(cmd, {"id": request_id, "decision": op_decision})
        if log is not None:
            log.append(m)
        return True

    return handler


def on_plan_ready(choice: str = "auto_mode", log: list | None = None):
    """plan_ready → zhuye_plan_approval（按 plan_id 去重）。"""
    seen: set[str] = set()

    def handler(app: DesktopApp, evt: dict) -> bool:
        if etype(evt) != "plan_ready":
            return False
        m = _msg(evt)
        pid = str(m.get("plan_id") or "")
        if pid and pid in seen:
            return True
        if pid:
            seen.add(pid)
        app.invoke("zhuye_plan_approval", {"id": pid, "choice": choice})
        if log is not None:
            log.append(m)
        return True

    return handler


def on_plan_request(choice: str = "auto_mode", log: list | None = None):
    """plan_request → zhuye_plan_approval。"""
    seen: set[str] = set()

    def handler(app: DesktopApp, evt: dict) -> bool:
        if etype(evt) != "plan_request":
            return False
        m = _msg(evt)
        pid = str(m.get("plan_id") or "")
        if pid and pid in seen:
            return True
        if pid:
            seen.add(pid)
        app.invoke("zhuye_plan_approval", {"id": pid, "choice": choice})
        if log is not None:
            log.append(m)
        return True

    return handler


def on_question(answer, log: list | None = None):
    """ask_user_question → zhuye_ask_user_question_response。"""

    def handler(app: DesktopApp, evt: dict) -> bool:
        if etype(evt) != "ask_user_question":
            return False
        m = _msg(evt)
        app.invoke(
            "zhuye_ask_user_question_response",
            {"id": m.get("request_id"), "answers": {"answers": answer(m)}},
        )
        if log is not None:
            log.append(m)
        return True

    return handler


def on_input(text: str, log: list | None = None):
    """ask_user / ask_user_input → zhuye_ask_user_input_response。"""

    def handler(app: DesktopApp, evt: dict) -> bool:
        if etype(evt) not in ("ask_user", "ask_user_input"):
            return False
        m = _msg(evt)
        app.invoke("zhuye_ask_user_input_response", {"id": m.get("request_id"), "text": text})
        if log is not None:
            log.append(m)
        return True

    return handler


def on_elicitation(action: str = "accept", content: dict | None = None, log: list | None = None):
    """mcp_elicitation → zhuye_mcp_elicitation_response。"""
    seen: set[str] = set()

    def handler(app: DesktopApp, evt: dict) -> bool:
        if etype(evt) != "mcp_elicitation":
            return False
        m = _msg(evt)
        req_id = m.get("request_id")
        if not req_id or req_id in seen:
            return True
        seen.add(req_id)
        payload: dict[str, Any] = {"id": req_id, "action": action}
        if action == "accept" and content is not None:
            payload["content"] = content
        app.invoke("zhuye_mcp_elicitation_response", payload)
        if log is not None:
            log.append(m)
        return True

    return handler


def skip_all(cx: DesktopCtx, names: list[str], reason: str) -> None:
    """真模型未按提示触发特定工具路径时，逐项记为 skip。"""
    for name in names:
        cx.checks.skip(name, reason)


# ── request_echo Wire 解析助手（与上游同源）──────────────────────────────────


def last_json(text: str) -> dict | None:
    decoder = json.JSONDecoder()
    best: dict | None = None
    best_end = -1
    pos = text.find("{")
    while pos != -1:
        try:
            obj, end = decoder.raw_decode(text, pos)
        except json.JSONDecodeError:
            pos = text.find("{", pos + 1)
            continue
        if isinstance(obj, dict) and end > best_end:
            best, best_end = obj, end
        pos = text.find("{", pos + 1)
    return best


def _wire_content_text(content) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for block in content:
            if isinstance(block, str):
                parts.append(block)
            elif isinstance(block, dict):
                inner = block.get("text")
                if isinstance(inner, list):
                    inner = " ".join(str(x.get("text", "")) for x in inner if isinstance(x, dict))
                parts.append(str(inner if inner is not None else block.get("content") or ""))
        return "\n".join(parts)
    if isinstance(content, dict):
        return str(content.get("text") or content.get("content") or "")
    return ""


def echo_system(echo: str) -> str:
    data = last_json(echo) or {}
    blocks = data.get("system")
    if not blocks:
        sys_inst = data.get("systemInstruction")
        if isinstance(sys_inst, dict):
            blocks = sys_inst.get("parts")
    if not blocks:
        blocks = [
            _wire_content_text(m.get("content"))
            for m in data.get("messages") or []
            if m.get("role") == "system"
        ]
    parts = []
    for b in blocks or []:
        if isinstance(b, str):
            parts.append(b)
        elif isinstance(b, dict):
            parts.append(str(b.get("text") or ""))
        elif isinstance(b, list):
            parts.append(_wire_content_text(b))
    return "\n".join(p for p in parts if p)


def echo_user_texts(text: str) -> list[str]:
    data = last_json(text)
    if not data:
        return []
    out = []
    for m in data.get("messages") or []:
        if m.get("role") == "user":
            out.append(_wire_content_text(m.get("content")))
    for c in data.get("contents") or []:
        if c.get("role") == "user":
            out.append(_wire_content_text(c.get("parts")))
    return out


def echo_tools(text: str) -> list[str]:
    data = last_json(text)
    out = []
    for item in (data or {}).get("tools") or []:
        if isinstance(item, str):
            out.append(item)
        elif isinstance(item, dict):
            if "functionDeclarations" in item:
                for decl in item.get("functionDeclarations") or []:
                    out.append(str(decl.get("name") or ""))
            else:
                fn = item.get("function")
                out.append(str((fn or {}).get("name") or item.get("name") or ""))
    return out


def echo_messages(text: str) -> list[dict]:
    data = last_json(text)
    out = []
    for m in (data or {}).get("messages") or []:
        out.append({"role": m.get("role") or "", "text": _wire_content_text(m.get("content"))})
    return out
