#!/usr/bin/env python3
"""桌面侧假网关的严格请求校验。

只检查引擎发给模型的 wire 请求体，不依赖子模块实现。校验失败时由
`DesktopScriptedGateway` 返回 HTTP 400，并把原因记入违规日志。
"""

from __future__ import annotations

import json
import math
import re
from typing import Any

# 与上游 MCP 工具名规整口径一致：仅 ASCII 字母数字、下划线与连字符，长度 1–64。
TOOL_NAME_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")

# 引擎会在请求中插入只含系统提醒的用户消息（常见于尾部，工具结果后也会再插一条）。
_REMINDER_MARK = "<system-reminder"
# 压缩摘要侧车调用会把待压缩历史整段塞进提示词，规模可以暂时超过场景窗口。
_SUMMARIZER_MARK = "你是一个专业的对话摘要助手"


def validate_request(
    dialect: str,
    request: dict[str, Any],
    *,
    context_window: int | None = None,
) -> list[str]:
    """返回违规原因列表；空列表表示请求合法。"""
    view = _normalize_view(dialect, request if isinstance(request, dict) else {})
    violations: list[str] = []
    violations.extend(_check_tool_names(view))
    violations.extend(_check_tool_pairing(view))
    violations.extend(_check_content_blocks(view))
    violations.extend(_check_role_alternation(view))
    if context_window is not None:
        violations.extend(_check_context_window(view, int(context_window)))
    return violations


def estimate_tokens(text: str) -> int:
    """按引擎启发式粗估 token：CJK 约 1 token/字，其余约 3.5 字符/token，向上取整。"""
    if not text:
        return 0
    cjk = 0
    other = 0
    for ch in text:
        code = ord(ch)
        if (
            0x3000 <= code <= 0x303F
            or 0x3040 <= code <= 0x30FF
            or 0x3400 <= code <= 0x4DBF
            or 0x4E00 <= code <= 0x9FFF
            or 0xF900 <= code <= 0xFAFF
            or 0xFF00 <= code <= 0xFFEF
            or 0xAC00 <= code <= 0xD7AF
        ):
            cjk += 1
        else:
            other += 1
    return math.ceil(cjk + other / 3.5)


def request_blob(request: dict[str, Any]) -> str:
    """把请求体压成可检索文本，供会话键提取与窗口估算复用。"""
    try:
        return json.dumps(request, ensure_ascii=False)
    except (TypeError, ValueError):
        return str(request)


# ── 方言归一 ────────────────────────────────────────────────────────────────


def _normalize_view(dialect: str, request: dict[str, Any]) -> dict[str, Any]:
    if dialect == "anthropic":
        return _view_anthropic(request)
    if dialect == "google":
        return _view_google(request)
    return _view_openai(request)


def _view_openai(request: dict[str, Any]) -> dict[str, Any]:
    messages = []
    for raw in request.get("messages") or []:
        if not isinstance(raw, dict):
            continue
        role = str(raw.get("role") or "")
        tool_calls = []
        for call in raw.get("tool_calls") or []:
            if not isinstance(call, dict):
                continue
            fn = call.get("function") if isinstance(call.get("function"), dict) else {}
            tool_calls.append(
                {
                    "id": str(call.get("id") or ""),
                    "name": str(fn.get("name") or call.get("name") or ""),
                    "arguments": fn.get("arguments")
                    if "arguments" in fn
                    else call.get("arguments"),
                }
            )
        tool_result_id = str(raw.get("tool_call_id") or "") if role == "tool" else ""
        messages.append(
            {
                "role": role,
                "content": raw.get("content"),
                "tool_calls": tool_calls,
                "tool_result_id": tool_result_id,
                "tool_result_name": "",
            }
        )
    tools = []
    for item in request.get("tools") or []:
        if isinstance(item, str):
            tools.append(item)
        elif isinstance(item, dict):
            fn = item.get("function") if isinstance(item.get("function"), dict) else {}
            tools.append(str(fn.get("name") or item.get("name") or ""))
    return {"messages": messages, "tools": tools, "request": request}


def _view_anthropic(request: dict[str, Any]) -> dict[str, Any]:
    messages = []
    system = request.get("system")
    if system:
        messages.append(
            {
                "role": "system",
                "content": system,
                "tool_calls": [],
                "tool_result_id": "",
                "tool_result_name": "",
            }
        )
    for raw in request.get("messages") or []:
        if not isinstance(raw, dict):
            continue
        role = str(raw.get("role") or "")
        content = raw.get("content")
        tool_calls = []
        tool_result_id = ""
        tool_result_name = ""
        if isinstance(content, list):
            for block in content:
                if not isinstance(block, dict):
                    continue
                btype = block.get("type")
                if btype == "tool_use":
                    tool_calls.append(
                        {
                            "id": str(block.get("id") or ""),
                            "name": str(block.get("name") or ""),
                            "arguments": block.get("input"),
                        }
                    )
                elif btype == "tool_result":
                    tool_result_id = str(block.get("tool_use_id") or "")
                    tool_result_name = str(block.get("name") or "")
        messages.append(
            {
                "role": role,
                "content": content,
                "tool_calls": tool_calls,
                "tool_result_id": tool_result_id,
                "tool_result_name": tool_result_name,
            }
        )
    tools = []
    for item in request.get("tools") or []:
        if isinstance(item, dict):
            tools.append(str(item.get("name") or ""))
        elif isinstance(item, str):
            tools.append(item)
    return {"messages": messages, "tools": tools, "request": request}


def _view_google(request: dict[str, Any]) -> dict[str, Any]:
    messages = []
    sys_inst = request.get("systemInstruction")
    if isinstance(sys_inst, dict):
        messages.append(
            {
                "role": "system",
                "content": sys_inst.get("parts"),
                "tool_calls": [],
                "tool_result_id": "",
                "tool_result_name": "",
            }
        )
    for raw in request.get("contents") or []:
        if not isinstance(raw, dict):
            continue
        role_raw = str(raw.get("role") or "")
        role = "assistant" if role_raw == "model" else role_raw
        tool_calls = []
        tool_result_id = ""
        tool_result_name = ""
        parts = raw.get("parts") or []
        if isinstance(parts, list):
            for part in parts:
                if not isinstance(part, dict):
                    continue
                call = part.get("functionCall")
                if isinstance(call, dict):
                    tool_calls.append(
                        {
                            "id": str(call.get("id") or call.get("name") or ""),
                            "name": str(call.get("name") or ""),
                            "arguments": call.get("args"),
                        }
                    )
                resp = part.get("functionResponse")
                if isinstance(resp, dict):
                    tool_result_name = str(resp.get("name") or "")
                    tool_result_id = str(resp.get("id") or tool_result_name)
        messages.append(
            {
                "role": role,
                "content": parts,
                "tool_calls": tool_calls,
                "tool_result_id": tool_result_id,
                "tool_result_name": tool_result_name,
            }
        )
    tools = []
    for item in request.get("tools") or []:
        if isinstance(item, dict):
            for decl in item.get("functionDeclarations") or []:
                if isinstance(decl, dict):
                    tools.append(str(decl.get("name") or ""))
            if item.get("name"):
                tools.append(str(item.get("name") or ""))
        elif isinstance(item, str):
            tools.append(item)
    return {"messages": messages, "tools": tools, "request": request}


# ── 各项检查 ────────────────────────────────────────────────────────────────


def _check_tool_names(view: dict[str, Any]) -> list[str]:
    names: list[str] = []
    names.extend(view.get("tools") or [])
    for msg in view.get("messages") or []:
        for call in msg.get("tool_calls") or []:
            names.append(str(call.get("name") or ""))
        result_name = str(msg.get("tool_result_name") or "")
        if result_name:
            names.append(result_name)
    bad = []
    seen: set[str] = set()
    for name in names:
        if name in seen:
            continue
        seen.add(name)
        if not TOOL_NAME_RE.match(name):
            bad.append(f"工具名不合法: {name!r}（须匹配 ^[A-Za-z0-9_-]{{1,64}}$）")
    return bad


def _check_tool_pairing(view: dict[str, Any]) -> list[str]:
    """按出现顺序配对：每次工具调用之后、下一次模型续写之前必须出现对应结果。

    Google 方言可能没有 call id，此时退化为按工具名配对。
    """
    pending: list[tuple[str, str]] = []
    unpaired_results: list[str] = []
    for msg in view.get("messages") or []:
        for call in msg.get("tool_calls") or []:
            pending.append((str(call.get("id") or ""), str(call.get("name") or "")))
        result_id = str(msg.get("tool_result_id") or "")
        result_name = str(msg.get("tool_result_name") or "")
        if not result_id and not result_name:
            continue
        matched = False
        for idx, (call_id, call_name) in enumerate(pending):
            if result_id and call_id and result_id == call_id:
                pending.pop(idx)
                matched = True
                break
            if (not result_id or not call_id) and result_name and result_name == call_name:
                pending.pop(idx)
                matched = True
                break
        if not matched:
            unpaired_results.append(result_id or result_name)
    out = []
    if pending:
        detail = ", ".join(f"{cid or '?'}:{name or '?'}" for cid, name in pending)
        out.append(f"工具调用缺少对应结果: {detail}")
    if unpaired_results:
        out.append("工具结果缺少对应调用: " + ", ".join(unpaired_results))
    return out


def _check_content_blocks(view: dict[str, Any]) -> list[str]:
    bad: list[str] = []
    for idx, msg in enumerate(view.get("messages") or []):
        role = msg.get("role") or ""
        content = msg.get("content")
        has_tools = bool(msg.get("tool_calls"))
        # 助手只发起工具调用时，content 允许缺省或 null。
        if role == "assistant" and has_tools and content in (None, "", []):
            continue
        if role == "tool":
            # 工具结果允许空输出，但仍要求 content 字段存在且不是空数组占位。
            if content is None:
                bad.append(f"消息[{idx}] 工具结果缺少 content")
            continue
        if content is None:
            if role in ("user", "system"):
                bad.append(f"消息[{idx}] {role} 内容为空")
            continue
        if isinstance(content, str):
            if content == "":
                bad.append(f"消息[{idx}] {role} 文本内容为空")
            continue
        if isinstance(content, list):
            if not content:
                bad.append(f"消息[{idx}] {role} 内容块列表为空")
                continue
            for bidx, block in enumerate(content):
                if _block_is_empty(block):
                    bad.append(f"消息[{idx}] {role} 内容块[{bidx}] 为空")
            continue
        if isinstance(content, dict) and _block_is_empty(content):
            bad.append(f"消息[{idx}] {role} 内容块为空")
    return bad


def _block_is_empty(block: Any) -> bool:
    if block is None:
        return True
    if isinstance(block, str):
        return block == ""
    if not isinstance(block, dict):
        return False
    btype = str(block.get("type") or "")
    if btype in ("tool_use", "tool_result", "image", "image_url", "input_audio", "document"):
        return False
    if "functionCall" in block or "functionResponse" in block:
        return False
    if "image_url" in block or "inlineData" in block or "inline_data" in block:
        return False
    if btype in ("text", "") or "text" in block:
        text = block.get("text")
        if isinstance(text, list):
            return not any(
                (isinstance(x, dict) and str(x.get("text") or ""))
                or (isinstance(x, str) and x)
                for x in text
            )
        if text is None and btype == "text":
            return True
        if isinstance(text, str) and text == "":
            # 仅当该块除 type/text 外没有其它载荷时才视为空文本块。
            extras = {
                k
                for k in block
                if k not in ("type", "text", "cache_control")
            }
            return not extras
    return False


def _is_reminder_only(msg: dict[str, Any]) -> bool:
    if (msg.get("role") or "") != "user":
        return False
    if msg.get("tool_calls") or msg.get("tool_result_id") or msg.get("tool_result_name"):
        return False
    text = _content_text(msg.get("content")).strip()
    if not text:
        return False
    # 允许提醒前后夹少量空白；正文必须整体落在 system-reminder 信封内。
    if _REMINDER_MARK not in text:
        return False
    stripped = re.sub(
        r"<system-reminder\b[^>]*>.*?</system-reminder>",
        "",
        text,
        flags=re.DOTALL,
    )
    return stripped.strip() == ""


def _content_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts = []
        for block in content:
            if isinstance(block, str):
                parts.append(block)
            elif isinstance(block, dict):
                if "text" in block:
                    inner = block.get("text")
                    if isinstance(inner, list):
                        parts.append(
                            " ".join(
                                str(x.get("text", "")) for x in inner if isinstance(x, dict)
                            )
                        )
                    else:
                        parts.append(str(inner or ""))
                elif isinstance(block.get("content"), str):
                    parts.append(block.get("content") or "")
        return "\n".join(parts)
    if isinstance(content, dict):
        return str(content.get("text") or content.get("content") or "")
    return ""


def _is_tool_result_message(msg: dict[str, Any]) -> bool:
    role = msg.get("role") or ""
    if role == "tool":
        return True
    return bool(msg.get("tool_result_id") or msg.get("tool_result_name"))


def _check_role_alternation(view: dict[str, Any]) -> list[str]:
    """检查对话角色是否可衔接。

    放宽口径：
    - 纯 `<system-reminder>` 用户消息不计入（可出现在尾部，也可夹在工具结果与下一轮助手之间）；
    - 两条助手消息之间若只隔着纯提醒，视为 Stop hook / 子代理完成后的合法续写；
    - 工具结果（OpenAI 的 `tool` 角色，或 Anthropic/Google 挂在 user 上的结果）视为合法间隔，
      允许 `assistant → tool → assistant` 的工具回路。
    """
    kept: list[tuple[str, bool]] = []
    saw_reminder = False
    for msg in view.get("messages") or []:
        role = msg.get("role") or ""
        if role == "system":
            continue
        if _is_reminder_only(msg):
            # 提醒本身不占交替位，但会隔开前后两条助手消息（Stop hook / 子代理完成续写）。
            saw_reminder = True
            continue
        if _is_tool_result_message(msg):
            kept.append(("tool", saw_reminder))
            saw_reminder = False
            continue
        if role in ("user", "assistant"):
            kept.append((role, saw_reminder))
            saw_reminder = False
        elif role:
            kept.append((role, saw_reminder))
            saw_reminder = False

    if not kept:
        return []

    # 合法后继：工具结果可以跟在助手或另一条工具结果之后，随后再接助手或用户。
    allowed = {
        None: {"user", "assistant", "tool"},
        "user": {"assistant"},
        "assistant": {"user", "tool"},
        "tool": {"tool", "assistant", "user"},
    }
    bad: list[str] = []
    prev = None
    for role, reminded in kept:
        if role not in ("user", "assistant", "tool"):
            bad.append(f"未知对话角色: {role}")
            prev = role
            continue
        # 引擎会在助手作答后插入纯提醒，再让模型续写，形态上是 assistant → assistant。
        assistant_continue = prev == "assistant" and role == "assistant" and reminded
        if role not in allowed.get(prev, set()) and not assistant_continue:
            if prev == role:
                bad.append(f"角色未交替: 连续两个 {role}")
            else:
                bad.append(f"角色未交替: {prev} 之后出现 {role}")
        prev = role
    return bad


def _estimate_view_tokens(view: dict[str, Any]) -> int:
    """估算会话上下文规模：系统提示、消息正文、工具调用参数与工具结果。

    不把 tools 目录的 JSON schema 算进去。场景声明的窗口对应引擎压缩所看的
    对话水位；工具清单体积稳定，计入后会把合法的小窗口首轮请求误判超窗。
    """
    total = 0
    for msg in view.get("messages") or []:
        total += estimate_tokens(_content_text(msg.get("content")))
        for call in msg.get("tool_calls") or []:
            total += estimate_tokens(str(call.get("name") or ""))
            args = call.get("arguments")
            if args is None:
                continue
            if isinstance(args, str):
                total += estimate_tokens(args)
            else:
                total += estimate_tokens(request_blob(args) if isinstance(args, dict) else str(args))
    return total


def _is_summarizer_request(view: dict[str, Any]) -> bool:
    return _SUMMARIZER_MARK in request_blob(view.get("request") or {})


def _check_context_window(view: dict[str, Any], window: int) -> list[str]:
    if window <= 0:
        return []
    # 摘要侧车请求的职责就是消化超窗历史，不能按主回合窗口直接 400。
    if _is_summarizer_request(view):
        return []
    tokens = _estimate_view_tokens(view)
    if tokens > window:
        return [f"请求上下文规模约 {tokens} token，超过场景声明窗口 {window}"]
    return []
