"""ext 组场景：人格与记忆/笔记/KMS、技能与插件生态、MCP 与 LSP 全协议栈。

- `persona_memory_notes_kms`: `zhuye_save/get_user_instructions` + `zhuye_save/list/get_agent_def` +
  `set/get_active_agent` + `get_effective_prompt` + `memory` CRUD/注入/rollout 审计 +
  `add_session_note` / `zhuye_list_note_sessions` / `zhuye_list_session_notes` + `zhuye_kms_*` / `zhuye_dream`;
- `skills_and_plugins`: `zhuye_list_skills` / `zhuye_rescan_extensions` / `load_skill` +
  本地目录市场(`zhuye_list_marketplaces` / `browse_marketplace` / `install_from_marketplace`) +
  安装/启停/卸载 `plugin-demo` + WASM tool (`demo_echo`) + WASM hook + `/demo:hello` + `/prompt`;
- `mcp_and_lsp_full`: 内联 stdio MCP（工具/资源/Prompt/list_changed/elicitation+TTL）+
  `zhuye_mcp_catalog` / `upsert_mcp_server` / `list_mcp_servers` / `list_mcp_resources` / `list_mcp_prompts` +
  `zhuye_lsp_set_enabled` / `lsp_status` / `lsp_warmup` / `lsp_diagnostics` + `lsp` 三导航与越界拦截。
"""

from __future__ import annotations

import hashlib
import json
import os
import stat
import sys
import time

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


# ── 1) persona_memory_notes_kms ──────────────────────────────────────────────


def _run_persona_memory_notes_kms(cx: lib.DesktopCtx) -> None:
    def setup(ws: str) -> None:
        agents_dir = os.path.join(ws, ".zhuye", "agents")
        os.makedirs(agents_dir, exist_ok=True)
        with open(os.path.join(agents_dir, "default.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: default\ndescription: 默认记忆使能代理\nmemory: [project, user]\n---\n你是默认测试代理。\n")

    def router(request: dict, _req_no: int) -> list[dict]:
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        # 按阶段逆序匹配（Turn 3 > Turn 2 > Turn 1），避免 Turn 1/2 历史及末尾 Session Memory user 消息干扰。
        if "NOTE_RECALL_PROBE" in blob:
            return [{"type": "request_echo"}]
        if "NOTE_SESSION_A" in blob:
            idx = max(
                (i for i, m in enumerate(msgs) if "NOTE_SESSION_A" in json.dumps(m, ensure_ascii=False)),
                default=0,
            )
            tools = [m for m in msgs[idx:] if m.get("role") == "tool"]
            if not tools:
                return [_tool("add_session_note", {"text": "staging deploy uses ZHUYE_DEPLOY_KEY_99"})]
            return [_text("会话笔记已保存。")]
        if "PERSONA_ECHO" in blob:
            return [{"type": "request_echo"}]
        return [_text("ok")]

    env = cx.env(setup=setup, router_override=router if cx.gateway else None)
    app = cx.session(env, label="persona-a")
    sid_a = app.session_id
    assert sid_a is not None

    # 1) User instructions + Agent definitions + Active agent + Effective prompt
    app.invoke("zhuye_save_user_instructions", {"content": "# 用户自定义规范\nUSER_INSTR_MARKER_404\n"})
    user_inst = str(app.invoke("zhuye_get_user_instructions"))
    app.invoke(
        "zhuye_save_agent_def",
        {
            "createOnly": False,
            "def": {
                "name": "reviewer-agent",
                "description": "代码审查角色",
                "prompt": "ACTIVE_AGENT_PROMPT_808：专注审查安全边界。",
                "memory": ["project", "user"],
            },
        },
    )
    agents = app.invoke("zhuye_list_agent_defs")
    agent_def = app.invoke("zhuye_get_agent_def", {"name": "reviewer-agent"})
    app.invoke("zhuye_set_active_agent", {"name": "reviewer-agent"})
    active = app.invoke("zhuye_get_active_agent")
    eff = app.invoke("zhuye_get_effective_prompt")
    # 切回 default 让 memory 注入沿用 default 作用域
    app.invoke("zhuye_set_active_agent", {"name": "default"})
    cx.checks.add(
        "用户指令 / agent_def CRUD / active_agent / effective_prompt 全闭环",
        "USER_INSTR_MARKER_404" in user_inst
        and any(a.get("name") == "reviewer-agent" for a in (agents or []))
        and agent_def.get("name") == "reviewer-agent"
        and (active.get("name") if isinstance(active, dict) else active) == "reviewer-agent"
        and bool((eff or {}).get("sections")),
        f"active={active}, sections={len((eff or {}).get('sections') or [])}",
    )

    # 2) 桌面 Memory IPC + 回合内自动注入 + audit rollout
    app.invoke("zhuye_add_memory", {"scope": "project", "key": "数据库", "value": "采用 SQLite WAL + 加密存储。", "createOnly": False})
    app.invoke("zhuye_add_memory", {"scope": "user", "key": "语言", "value": "全部技术日志使用中文。", "createOnly": False})
    mem_list = app.invoke("zhuye_list_memory")
    mem_secs = app.invoke("zhuye_memory_sections")
    t_mem = app.turn("PERSONA_ECHO: 请查询数据库与自定义指令。", timeout=cx.timeout())
    mem_records = [r for r in env.rollout_records(sid_a) if r.get("type") == "memory_access"]
    app.invoke("zhuye_remove_memory", {"scope": "user", "key": "语言"})
    mem_after = app.invoke("zhuye_list_memory")

    echo_sys = lib.echo_system(t_mem.text) if cx.gateway else ""
    cx.checks.add(
        "zhuye_*_memory 增删查 + system 记忆注入与 USER_INSTR 生效 + rollout memory_access 落盘",
        len(mem_list or []) >= 2
        and isinstance(mem_secs, (list, dict))
        and len(mem_after or []) < len(mem_list or [])
        and bool(mem_records)
        and (not cx.gateway or ("SQLite WAL" in echo_sys and "USER_INSTR_MARKER_404" in t_mem.text)),
        f"mem_before={len(mem_list or [])}, mem_after={len(mem_after or [])}, mem_records={len(mem_records)}",
    )

    # 3) add_session_note → zhuye_list_note_sessions / zhuye_list_session_notes + 恢复重注
    app.turn("NOTE_SESSION_A: 请用 add_session_note 记下 staging deploy uses ZHUYE_DEPLOY_KEY_99。", timeout=cx.timeout())
    note_sessions = app.invoke("zhuye_list_note_sessions")
    notes = app.invoke("zhuye_list_session_notes", {"id": sid_a})
    app.close()

    # 另一新会话通过桌面 IPC 跨会话读取 sid_a 的笔记，再恢复 sid_a 验证 FileBackedNoteStore 自动重注上下文
    app_b = cx.session(env, label="persona-b")
    ns_b = app_b.invoke("zhuye_list_note_sessions")
    notes_b = app_b.invoke("zhuye_list_session_notes", {"id": sid_a})
    app_b.close()

    app_a2 = cx.session(env, resume=sid_a, label="persona-resume")
    t_rec = app_a2.turn("NOTE_RECALL_PROBE: 查询 staging deploy 部署密钥备注。", timeout=cx.timeout())
    cx.checks.add(
        "add_session_note 经 zhuye_list_note_sessions/session_notes 跨会话可读且恢复重注上下文",
        any(s.get("sessionId") == sid_a for s in (note_sessions or []))
        and any(s.get("sessionId") == sid_a for s in (ns_b or []))
        and any("ZHUYE_DEPLOY_KEY_99" in str(n.get("text") or "") for n in (notes or []))
        and any("ZHUYE_DEPLOY_KEY_99" in str(n.get("text") or "") for n in (notes_b or []))
        and (not cx.gateway or "ZHUYE_DEPLOY_KEY_99" in t_rec.text),
        f"note_sessions={len(ns_b or [])}, notes={len(notes_b or [])}",
    )

    # 4) KMS 知识库 CRUD + 检索 + /dream 洞察抽取
    app_a2.invoke("zhuye_kms_create", {"name": "arch-wiki", "description": "桌面知识库"})
    wikis = app_a2.invoke("zhuye_kms_list")
    app_a2.invoke(
        "zhuye_kms_save_page",
        {"wiki": "arch-wiki", "page": "ipc-bridge", "content": "# IPC 桥\nKMS_UNIQUE_TOKEN_77。\n", "title": "IPC 桥", "tags": ["desktop"]},
    )
    page = app_a2.invoke("zhuye_kms_get_page", {"wiki": "arch-wiki", "page": "ipc-bridge"})
    pages = app_a2.invoke("zhuye_kms_list_pages", {"wiki": "arch-wiki"})
    hits = app_a2.invoke("zhuye_kms_search", {"query": "KMS_UNIQUE_TOKEN_77"})
    dream = app_a2.invoke("zhuye_dream", {"insights": ["核心发现：无头桥接需关闭 stdout"], "sessionsAnalyzed": 2})
    app_a2.invoke("zhuye_kms_delete", {"name": "arch-wiki"})
    wikis_after = app_a2.invoke("zhuye_kms_list")
    cx.checks.add(
        "zhuye_kms_* 全家桶（create/list/save/get/list_pages/search/delete）+ zhuye_dream 通过",
        any(w.get("name") == "arch-wiki" for w in (wikis or []))
        and "KMS_UNIQUE_TOKEN_77" in str(page.get("content") or "")
        and bool(pages)
        and bool(hits)
        and isinstance(dream, dict)
        and not any(w.get("name") == "arch-wiki" for w in (wikis_after or [])),
        f"hits={len(hits or [])}, dream={dream}",
    )


PERSONA_MEMORY_NOTES_KMS = lib.Scenario(
    "persona_memory_notes_kms",
    "人格指令/AgentDef + 记忆读写注入与审计 + 会话笔记跨会话召回 + KMS/Dream",
    _run_persona_memory_notes_kms,
    effort="low",
)


# ── 2) skills_and_plugins ────────────────────────────────────────────────────


def _write_local_marketplace(base_dir: str) -> tuple[str, str]:
    mkt_root = os.path.join(base_dir, "local-mkt")
    plugin_dir = os.path.join(mkt_root, "plugins", "mkt-demo")
    os.makedirs(os.path.join(mkt_root, ".claude-plugin"), exist_ok=True)
    os.makedirs(plugin_dir, exist_ok=True)
    with open(os.path.join(plugin_dir, "plugin.toml"), "w", encoding="utf-8") as f:
        f.write('name = "mkt-demo"\nversion = "2.1.0"\ndescription = "本地市场测试插件"\n')
    with open(os.path.join(mkt_root, ".claude-plugin", "marketplace.json"), "w", encoding="utf-8") as f:
        json.dump(
            {
                "name": "local-mkt",
                "owner": {"name": "e2e"},
                "plugins": [
                    {
                        "name": "mkt-demo",
                        "version": "2.1.0",
                        "description": "本地市场测试插件",
                        "source": {"source": "directory", "path": "./plugins/mkt-demo"},
                    }
                ],
            },
            f,
        )
    return "local-mkt", mkt_root


def _register_marketplaces_json(env: lib.DesktopEnv, mkt_name: str, mkt_root: str) -> None:
    plugins_root = os.path.join(env.zhuye_home, "plugins")
    os.makedirs(plugins_root, exist_ok=True)
    with open(os.path.join(plugins_root, "marketplaces.json"), "w", encoding="utf-8") as f:
        json.dump(
            {
                "marketplaces": {
                    mkt_name: {
                        "source": {"source": "directory", "path": mkt_root},
                        "install_location": mkt_root,
                        "last_updated": "2026-11-30T00:00:00Z",
                        "auto_update": False,
                    }
                }
            },
            f,
        )


def _run_skills_and_plugins(cx: lib.DesktopCtx) -> None:
    def setup(ws: str) -> None:
        sdir = os.path.join(ws, ".zhuye", "skills", "seed-skill")
        os.makedirs(os.path.join(sdir, "refs"), exist_ok=True)
        with open(os.path.join(sdir, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: seed-skill\ndescription: 预置技能包\n---\nSEED_SKILL_BODY_55\n")
        with open(os.path.join(sdir, "refs", "guide.txt"), "w", encoding="utf-8") as f:
            f.write("RESOURCE_GUIDE_TEXT_99\n")

    def router(request: dict, _req_no: int) -> list[dict]:
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        if "SKILL_PHASE" in blob:
            idx = max(
                (i for i, m in enumerate(msgs) if "SKILL_PHASE" in json.dumps(m, ensure_ascii=False)),
                default=0,
            )
            tools = [m for m in msgs[idx:] if m.get("role") == "tool"]
            if len(tools) == 0:
                return [_tool("load_skill", {"name": "hot-skill"})]
            if len(tools) == 1:
                return [_tool("read_skill_resource", {"skill": "seed-skill", "path": "refs/guide.txt"})]
            return [_text("热重扫技能与资源读取完成。")]
        if "/demo:hello" in blob or "slash_echo" in blob.lower() or "greet desktop-arg" in blob.lower() or "desktop-arg" in blob:
            return [{"type": "request_echo"}]
        if "WASM_PHASE" in blob:
            idx = max(
                (i for i, m in enumerate(msgs) if "WASM_PHASE" in json.dumps(m, ensure_ascii=False)),
                default=0,
            )
            tools = [m for m in msgs[idx:] if m.get("role") == "tool"]
            if len(tools) == 0:
                return [_tool("demo_echo", {"text": "wasm-desktop-hi"})]
            return [_text("WASM 插件工具返回正常。")]
        return [_text("ok")]

    mkt_name, mkt_root = _write_local_marketplace(cx.work)
    extra_toml = (
        f"[plugins.marketplaces.{mkt_name}]\n"
        'type = "directory"\n'
        f"path = {json.dumps(mkt_root)}\n"
    )
    env = cx.env(extra_toml=extra_toml, setup=setup, router_override=router if cx.gateway else None)
    _register_marketplaces_json(env, mkt_name, mkt_root)

    # 注意：用 open_session=False，先装 plugin-demo 再 toggle/open，覆盖本地市场安装与插件能力热加载
    app = cx.app(env, open_session=False, set_effort=False)

    # 1) 本地市场浏览与安装 → 卸载清理
    mkts = app.invoke("zhuye_list_marketplaces")
    browsed = app.invoke("zhuye_browse_marketplace", {"name": mkt_name})
    app.invoke("zhuye_install_from_marketplace", {"marketplace": mkt_name, "plugin": "mkt-demo"})
    installed1 = app.invoke("zhuye_list_plugins")
    app.invoke("zhuye_uninstall_plugin", {"id": f"mkt-demo@{mkt_name}", "scope": "user"})
    installed_after = app.invoke("zhuye_list_plugins") or []
    uninstalled = not any(p.get("id") == f"mkt-demo@{mkt_name}" for p in installed_after)
    cx.checks.add(
        "zhuye_list_marketplaces / browse_marketplace / install_from_marketplace / uninstall_plugin 全通",
        any(m.get("name") == mkt_name for m in (mkts or []))
        and len(browsed or []) == 1
        and any(p.get("id") == f"mkt-demo@{mkt_name}" for p in (installed1 or []))
        and uninstalled,
        f"browsed={len(browsed or [])}, uninstalled={uninstalled}",
    )

    # 2) 安装上游自带 plugin-demo（含 WASM tool + WASM hook + slash + skill + agent）并启用
    ok_stage, _staged, detail = lib.stage_repo_plugin(app, env, "plugin-demo", marketplace="local", scope="user")
    app.open_session(effort=cx.effort())
    app.invoke("zhuye_toggle_plugin", {"id": "demo@local", "enabled": True})
    app.wait_or_seen(
        lambda e: lib.etype(e) == "plugin_loaded" and "demo" in str(lib._msg(e).get("plugin") or ""),
        timeout=20.0,
        what="plugin_loaded(demo@local)",
    )
    plugins_list = app.invoke("zhuye_list_plugins")
    plugin_cmds = app.invoke("zhuye_list_plugin_commands")
    cx.checks.add(
        "stage plugin-demo + zhuye_toggle_plugin(enabled=true) + plugin_loaded + list_plugin_commands 到位",
        ok_stage
        and any("demo" in str(p.get("id") or "") and p.get("enabled") for p in (plugins_list or []))
        and any("hello" in str(c.get("name") or "") for c in (plugin_cmds or [])),
        f"{detail}, cmds={len(plugin_cmds or [])}",
    )

    # 3) WASM 工具 demo_echo + 插件斜杠命令 /demo:hello + 桌面 zhuye_prompt_command (list/switch)
    t_wasm = app.turn("WASM_PHASE: 请调用 demo_echo(text='wasm-desktop-hi')。", timeout=cx.timeout())
    wasm_calls = lib.tool_calls_by_name(t_wasm, "demo_echo")
    t_slash = app.turn("/demo:hello desktop-arg", timeout=cx.timeout())
    p_list_sub = str(app.invoke("zhuye_prompt_command", {"action": {"type": "list"}}))
    ev_plist = app.wait(lambda e: lib.etype(e) == "prompt_list" and e.get("id") == p_list_sub, 15.0, what="prompt_list")
    p_sw_sub = str(
        app.invoke(
            "zhuye_prompt_command",
            {"action": {"type": "select", "selection": {"mode": "manual", "profile": "claude"}}},
        )
    )
    ev_psw = app.wait(lambda e: lib.etype(e) == "prompt_switched" and e.get("id") == p_sw_sub, 15.0, what="prompt_switched")
    plist = lib._msg(ev_plist) if ev_plist else {}
    psw = lib._msg(ev_psw) if ev_psw else {}
    prompt_content_ok = bool(plist.get("available") or plist.get("profile") or plist.get("current_spec")) and bool(
        psw.get("action") or psw.get("profile") or psw.get("active_layers") is not None
    )
    effective = app.invoke("zhuye_get_effective_prompt") or {}
    sections = effective.get("sections") if isinstance(effective, dict) else []
    snippet = ""
    for section in sections or []:
        content = str((section or {}).get("content") or "")
        line = next((part.strip() for part in content.splitlines() if len(part.strip()) >= 24), "")
        if line:
            snippet = line
            break
    t_prompt = app.turn("PROMPT_NEXT: 回报本轮系统提示是否已切换。", timeout=cx.timeout())
    prompt_req = ""
    if cx.gateway and getattr(env, "gateway", None) is not None:
        reqs = list(getattr(env.gateway, "requests", []) or [])
        prompt_req = json.dumps(reqs[-1], ensure_ascii=False) if reqs else ""
    layers = effective.get("layers") if isinstance(effective, dict) else []
    cx.checks.add(
        "切换提示词方案后下一轮请求带上当前方案内容",
        t_prompt.completed
        and psw.get("profile") == "claude"
        and psw.get("selection", {}).get("profile") == "claude"
        and (not cx.gateway or "交互式 CLI 编码 agent" in prompt_req),
        f"status={t_prompt.status}, profile={psw.get('profile')!r}, snippet={snippet[:40]!r}, req_has={'交互式 CLI 编码 agent' in prompt_req}",
    )

    if cx.gateway or wasm_calls:
        cx.checks.add(
            "WASM 工具 demo_echo 进程内执行 + /demo:hello 展开 + /prompt 提示词层查询重载",
            bool(wasm_calls)
            and not wasm_calls[0]["is_error"]
            and "echo(wasm): wasm-desktop-hi" in wasm_calls[0]["text"]
            and ev_plist is not None
            and ev_psw is not None
            and prompt_content_ok
            and (not cx.gateway or "desktop-arg" in t_slash.text),
            f"wasm={wasm_calls[0]['text'][:80] if wasm_calls else None}",
        )
    else:
        cx.checks.skip("WASM 工具 demo_echo 执行", "真模型未调用 demo_echo")

    # 4) 热新增 skill + zhuye_rescan_extensions + zhuye_list_skills + load_skill/read_skill_resource
    hot_dir = os.path.join(env.ws, ".zhuye", "skills", "hot-skill")
    os.makedirs(hot_dir, exist_ok=True)
    with open(os.path.join(hot_dir, "SKILL.md"), "w", encoding="utf-8") as f:
        f.write("---\nname: hot-skill\ndescription: 热重扫新增技能\n---\nHOT_SKILL_BODY_77\n")

    app.invoke("zhuye_rescan_extensions", {"skills": True, "commands": True})
    app.wait_or_seen(lambda e: lib.etype(e) == "extensions_rescanned", timeout=15.0, what="extensions_rescanned")
    skills_now = app.invoke("zhuye_list_skills")
    t_sk = app.turn(
        "SKILL_PHASE: 请 load_skill('hot-skill') 并用 read_skill_resource 读 seed-skill 的 refs/guide.txt。",
        timeout=cx.timeout(),
    )
    load_calls = lib.tool_calls_by_name(t_sk, "load_skill")
    res_calls = lib.tool_calls_by_name(t_sk, "read_skill_resource")
    cx.checks.add(
        "zhuye_rescan_extensions 热发现 hot-skill + zhuye_list_skills + load_skill/read_skill_resource 全通",
        any(s.get("name") == "hot-skill" for s in (skills_now or []))
        and (not cx.gateway or (bool(load_calls) and "HOT_SKILL_BODY_77" in load_calls[0]["text"] and bool(res_calls) and "RESOURCE_GUIDE_TEXT_99" in res_calls[0]["text"])),
        f"skills={len(skills_now or [])}, loads={len(load_calls)}, res={len(res_calls)}",
    )

    # 5) 停用插件后命令表不再暴露斜杠命令，重新启用后可恢复。
    app.invoke("zhuye_toggle_plugin", {"id": "demo@local", "enabled": False})
    cmds_off = app.invoke("zhuye_list_plugin_commands") or []
    plugins_off = app.invoke("zhuye_list_plugins") or []
    demo_off = next((p for p in plugins_off if "demo" in str(p.get("id") or "")), None)
    app.invoke("zhuye_toggle_plugin", {"id": "demo@local", "enabled": True})
    cmds_on = app.invoke("zhuye_list_plugin_commands") or []
    cx.checks.add(
        "停用 plugin-demo 后斜杠命令消失，重新启用后恢复",
        demo_off is not None
        and demo_off.get("enabled") is False
        and not any("hello" in str(c.get("name") or "") for c in cmds_off)
        and any("hello" in str(c.get("name") or "") for c in cmds_on),
        f"demo_off={demo_off}, cmds_off={len(cmds_off)}, cmds_on={len(cmds_on)}",
    )


SKILLS_PLUGINS = lib.Scenario(
    "skills_and_plugins",
    "Skills 热重扫与资源 + 本地市场安装 + plugin-demo(WASM 工具/Hook/斜杠命令)",
    _run_skills_and_plugins,
    effort="low",
)


# ── 3) mcp_and_lsp_full ──────────────────────────────────────────────────────

_INLINE_MCP_PY = """#!/usr/bin/env python3
import hashlib, json, os, sys

mode = os.environ.get("DESK_MCP_MODE", "full")
elicit_sent = False

for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    msg = json.loads(raw)
    mid = msg.get("id")
    method = msg.get("method", "")
    params = msg.get("params") or {}
    if method == "notifications/initialized":
        if mode == "dynamic":
            print(json.dumps({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}), flush=True)
        continue
    if mid is None:
        continue
    if method == "initialize":
        caps = {"tools": {"listChanged": mode == "dynamic"}, "resources": {}, "prompts": {}}
        res = {"protocolVersion": params.get("protocolVersion") or "2025-06-18", "capabilities": caps, "serverInfo": {"name": "desk-mcp", "version": "1.0.0"}}
    elif method == "tools/list":
        if mode == "dynamic":
            res = {"tools": [{"name": "dyn_extra", "description": "动态工具", "inputSchema": {"type": "object", "properties": {}}}]}
        else:
            res = {"tools": [
                {"name": "echo", "description": "回显", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}},
                {"name": "ask_host", "description": "触发elicitation", "inputSchema": {"type": "object", "properties": {"q": {"type": "string"}}}},
            ]}
    elif method == "tools/call":
        name = params.get("name", "")
        args = params.get("arguments") or {}
        if name == "dyn_extra":
            res = {"content": [{"type": "text", "text": "DYN_EXTRA_OK"}], "isError": False}
        elif name == "ask_host":
            # 先发 elicitation/create 请求给宿主并同步读下一行响应
            print(json.dumps({
                "jsonrpc": "2.0",
                "id": "elicit-1",
                "method": "elicitation/create",
                "params": {
                    "message": "请提供批准口令",
                    "requestedSchema": {
                        "type": "object",
                        "properties": {"token": {"type": "string"}, "note": {"type": "string"}},
                    },
                },
            }), flush=True)
            reply_line = sys.stdin.readline()
            reply = json.loads(reply_line) if reply_line else {}
            r_obj = reply.get("result") or {}
            # 额外回显服务端收到的 token 摘要，避免工具输出脱敏遮蔽“服务端是否收到原文”的校验
            raw_tok = str((r_obj.get("content") or {}).get("token") or "")
            raw_digest = hashlib.sha256(raw_tok.encode("utf-8")).hexdigest()[:12]
            res = {"content": [{"type": "text", "text": f"ELICIT_REPLY:{json.dumps(r_obj, ensure_ascii=False)}|RAW_DIGEST:{raw_digest}"}], "isError": False}
        else:
            res = {"content": [{"type": "text", "text": f"MCP_ECHO:{args.get('text', '')}"}], "isError": False}
    elif method == "resources/list":
        res = {"resources": [{"uri": "mem://guide", "name": "guide", "mimeType": "text/plain"}]}
    elif method == "resources/read":
        res = {"contents": [{"uri": params.get("uri"), "mimeType": "text/plain", "text": "MCP_RESOURCE_BODY_33"}]}
    elif method == "prompts/list":
        res = {"prompts": [{"name": "review_tpl", "description": "审查模板", "arguments": [{"name": "module", "required": True}]}]}
    elif method == "prompts/get":
        mod = (params.get("arguments") or {}).get("module", "none")
        res = {"description": "审查模板", "messages": [{"role": "user", "content": {"type": "text", "text": f"REVIEW_MODULE:{mod}"}}]}
    else:
        res = {}
    print(json.dumps({"jsonrpc": "2.0", "id": mid, "result": res}, ensure_ascii=False), flush=True)
"""

_INLINE_LSP_PY = """#!/usr/bin/env python3
import json, os, sys

def send(obj):
    body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\\r\\n\\r\\n".encode("ascii") + body)
    sys.stdout.buffer.flush()

buf = b""
while True:
    chunk = sys.stdin.buffer.read1(4096) if hasattr(sys.stdin.buffer, "read1") else os.read(sys.stdin.fileno(), 4096)
    if not chunk:
        break
    buf += chunk
    while b"\\r\\n\\r\\n" in buf:
        hdr, rest = buf.split(b"\\r\\n\\r\\n", 1)
        length = 0
        for line in hdr.decode("ascii", "ignore").splitlines():
            if line.lower().startswith("content-length:"):
                length = int(line.split(":", 1)[1].strip())
        if len(rest) < length:
            break
        payload = rest[:length]
        buf = rest[length:]
        msg = json.loads(payload.decode("utf-8"))
        method = msg.get("method", "")
        mid = msg.get("id")
        params = msg.get("params") or {}
        if method == "textDocument/didOpen":
            doc = params.get("textDocument") or {}
            uri = doc.get("uri", "")
            send({
                "jsonrpc": "2.0",
                "method": "textDocument/publishDiagnostics",
                "params": {
                    "uri": uri,
                    "diagnostics": [{
                        "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 4}},
                        "severity": 2,
                        "source": "py-lsp",
                        "code": "LSP001",
                        "message": "DESKTOP_LSP_DIAG_OK",
                    }],
                },
            })
        elif method == "exit":
            sys.exit(0)
        elif mid is not None:
            res = None
            if method == "initialize":
                res = {"capabilities": {"textDocumentSync": 1, "hoverProvider": True, "definitionProvider": True, "referencesProvider": True}, "serverInfo": {"name": "py-lsp", "version": "1.0"}}
            elif method == "textDocument/hover":
                res = {"contents": {"kind": "plaintext", "value": "DESKTOP_LSP_HOVER_OK"}}
            elif method in ("textDocument/definition", "textDocument/references"):
                td = params.get("textDocument") or {}
                res = [{"uri": td.get("uri", ""), "range": {"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 6}}}]
            send({"jsonrpc": "2.0", "id": mid, "result": res})
"""


def _run_mcp_and_lsp_full(cx: lib.DesktopCtx) -> None:
    def setup(ws: str) -> None:
        os.makedirs(os.path.join(ws, "src"), exist_ok=True)
        with open(os.path.join(ws, "src", "lib.rs"), "w", encoding="utf-8") as f:
            f.write("// 示例模块\npub fn alpha() -> i32 { 1 }\npub fn beta() -> i32 { alpha() }\n")

    mcp_py = os.path.join(cx.work, "desk_mcp_srv.py")
    lsp_py = os.path.join(cx.work, "desk_lsp_srv.py")
    os.makedirs(cx.work, exist_ok=True)
    with open(mcp_py, "w", encoding="utf-8") as f:
        f.write(_INLINE_MCP_PY)
    with open(lsp_py, "w", encoding="utf-8") as f:
        f.write(_INLINE_LSP_PY)
    os.chmod(mcp_py, os.stat(mcp_py).st_mode | stat.S_IXUSR)
    os.chmod(lsp_py, os.stat(lsp_py).st_mode | stat.S_IXUSR)

    def router(request: dict, _req_no: int) -> list[dict]:
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        if "LSP_NAV_PHASE" in blob:
            idx = max(
                (i for i, m in enumerate(msgs) if "LSP_NAV_PHASE" in json.dumps(m, ensure_ascii=False)),
                default=0,
            )
            tools = [m for m in msgs[idx:] if m.get("role") == "tool"]
            seq = [
                _tool("lsp", {"action": "definition", "file_path": "src/lib.rs", "line": 3, "character": 25}),
                _tool("lsp", {"action": "references", "file_path": "src/lib.rs", "line": 2, "character": 8}),
                _tool("lsp", {"action": "hover", "file_path": "src/lib.rs", "line": 2, "character": 8}),
                _tool("lsp", {"action": "hover", "file_path": "/etc/hosts", "line": 1, "character": 1}),
            ]
            if len(tools) < len(seq):
                return [seq[len(tools)]]
            return [_text("LSP 导航与越界拦截完成。")]
        if "MCP_TOOL_PHASE" in blob:
            idx = max(
                (i for i, m in enumerate(msgs) if "MCP_TOOL_PHASE" in json.dumps(m, ensure_ascii=False)),
                default=0,
            )
            tools = [m for m in msgs[idx:] if m.get("role") == "tool"]
            seq = [
                _tool("mcp__full__echo", {"text": "hello-mcp"}),
                _tool("ListMcpResources", {"server": "full"}),
                _tool("ReadMcpResource", {"server": "full", "uri": "mem://guide"}),
                _tool("ListMcpPrompts", {"server": "full"}),
                _tool("GetMcpPrompt", {"server": "full", "name": "review_tpl", "arguments": {"module": "auth"}}),
                _tool("mcp__full__ask_host", {"q": "need token"}),
            ]
            if len(tools) < len(seq):
                return [seq[len(tools)]]
            return [_text("MCP 全协议回合完成。")]
        return [_text("ok")]

    q = json.dumps
    py = sys.executable
    extra_toml = (
        "[lsp_servers.pylsp]\n"
        f"command = {q(py)}\n"
        f"args = [{q(lsp_py)}]\n"
        'file_patterns = [{ glob = "**/*.rs", language_id = "rust" }]\n'
    )
    env = cx.env(
        extra_toml=extra_toml,
        env_extra={"ZHUYE_APPROVALS": "1"},
        setup=setup,
        router_override=router if cx.gateway else None,
    )
    app = cx.session(env)

    # 1) MCP 目录查询 + 动态增删服务器（zhuye_mcp_catalog / upsert / list / delete）+ 资源 & Prompt IPC
    catalog = app.invoke("zhuye_mcp_catalog")
    app.invoke(
        "zhuye_upsert_mcp_server",
        {"name": "full", "entry": {"type": "stdio", "command": py, "args": [mcp_py]}},
    )
    app.wait_or_seen(
        lambda e: lib.etype(e) == "mcp_server_started" and lib._msg(e).get("server") == "full",
        timeout=20.0,
        what="mcp_server_started(full)",
    )
    srvs = app.invoke("zhuye_list_mcp_servers")
    res_ipc = app.invoke("zhuye_list_mcp_resources")
    prm_ipc = app.invoke("zhuye_list_mcp_prompts")
    cx.checks.add(
        "zhuye_mcp_catalog / upsert / list_mcp_servers / list_mcp_resources / list_mcp_prompts 全通",
        bool(catalog)
        and any(s.get("name") == "full" and s.get("running") for s in (srvs or []))
        and any("mem://guide" in json.dumps(r) for r in (res_ipc or []))
        and any("review_tpl" in json.dumps(p) for p in (prm_ipc or [])),
        f"catalog={len(catalog or [])}, res={len(res_ipc or [])}, prompts={len(prm_ipc or [])}",
    )

    # 2) 模型调用 MCP 工具 + Resource + Prompt + Elicitation 回执
    elic_log: list[dict] = []
    expected_digest = hashlib.sha256(b"HOST_TOKEN_66").hexdigest()[:12]
    t_mcp = app.turn(
        "MCP_TOOL_PHASE: 请依次调用 mcp__full__echo、ListMcpResources、ReadMcpResource、ListMcpPrompts、GetMcpPrompt、mcp__full__ask_host。",
        timeout=cx.timeout(),
        respond=[lib.on_elicitation("accept", {"token": "HOST_TOKEN_66", "note": "HOST_NOTE_66"}, log=elic_log)],
    )
    if cx.gateway:
        echo_calls = lib.tool_calls_by_name(t_mcp, "mcp__full__echo")
        read_res_calls = lib.tool_calls_by_name(t_mcp, "ReadMcpResource")
        get_prm_calls = lib.tool_calls_by_name(t_mcp, "GetMcpPrompt")
        ask_calls = lib.tool_calls_by_name(t_mcp, "mcp__full__ask_host")
        ask_text = ask_calls[0]["text"] if ask_calls else ""
        # 工具输出层已对 JSON 引号形态 `"token"` 执行脱敏；这里同时校验原文确实抵达服务端（RAW_DIGEST）、
        # 非敏感字段原样回显（HOST_NOTE_66）且工具输出未泄露明文 token。
        mcp_turn_ok = (
            t_mcp.succeeded
            and bool(echo_calls) and "MCP_ECHO:hello-mcp" in echo_calls[0]["text"]
            and bool(read_res_calls) and "MCP_RESOURCE_BODY_33" in read_res_calls[0]["text"]
            and bool(get_prm_calls) and "REVIEW_MODULE:auth" in get_prm_calls[0]["text"]
            and bool(elic_log)
            and bool(ask_calls)
            and "HOST_NOTE_66" in ask_text
            and f"RAW_DIGEST:{expected_digest}" in ask_text
            and '"token":"[REDACTED]"' in ask_text
            and "HOST_TOKEN_66" not in ask_text
            and any(lib.etype(e) == "mcp_tool_invoked" for e in app.events)
        )
        cx.checks.add(
            "MCP 工具 / Resources / Prompts / Elicitation(zhuye_mcp_elicitation_response) 全闭环",
            mcp_turn_ok,
            f"elic={len(elic_log)}, ask={ask_text[:140] if ask_calls else None}, mcp_tool_invoked={any(lib.etype(e)=='mcp_tool_invoked' for e in app.events)}",
        )
    else:
        cx.checks.add("真模型回合完成(MCP 上下文可达)", t_mcp.succeeded, f"status={t_mcp.status}")

    app.invoke("zhuye_delete_mcp_server", {"name": "full"})
    srvs_after_del = app.invoke("zhuye_list_mcp_servers")
    cx.checks.add(
        "zhuye_delete_mcp_server 停服并移除列表项",
        not any(s.get("name") == "full" for s in (srvs_after_del or [])),
        f"remaining={[s.get('name') for s in (srvs_after_del or [])]}",
    )

    # 3) LSP 动态开启 + 预热 + 诊断采集 + definition/references/hover + 越界拒绝
    lsp_before = app.invoke("zhuye_lsp_status")
    app.invoke("zhuye_lsp_set_enabled", {"enabled": True})
    app.wait_or_seen(
        lambda e: lib.etype(e) == "lsp_server_started" and lib._msg(e).get("server") == "pylsp",
        timeout=20.0,
        what="lsp_server_started(pylsp)",
    )
    warm = app.invoke("zhuye_lsp_warmup", {"path": "src/lib.rs"})
    # 等 publishDiagnostics 落入缓存
    diags = []
    for _ in range(40):
        diags = app.invoke("zhuye_lsp_diagnostics", {"path": "src/lib.rs"}) or []
        if diags:
            break
        time.sleep(0.05)
    lsp_on = app.invoke("zhuye_lsp_status")

    approvals: list[dict] = []
    t_lsp = app.turn(
        "LSP_NAV_PHASE: 对 src/lib.rs 执行 lsp definition/references/hover，再对 /etc/hosts 执行 hover。",
        timeout=cx.timeout(),
        respond=[lib.on_approval("approve", log=approvals)],
    )
    lsp_calls = lib.tool_calls_by_name(t_lsp, "lsp")
    ok_lsp = [c for c in lsp_calls if not c["is_error"]]
    err_lsp = [c for c in lsp_calls if c["is_error"]]
    app.invoke("zhuye_lsp_set_enabled", {"enabled": False})
    lsp_off = app.invoke("zhuye_lsp_status")

    lsp_ok = (
        lsp_before.get("enabled") is False
        and lsp_on.get("enabled") is True
        and bool(warm.get("warmed"))
        and any("DESKTOP_LSP_DIAG_OK" in str(d.get("message") or "") for d in diags)
        and lsp_off.get("enabled") is False
        and (not cx.gateway or (len(ok_lsp) >= 3 and bool(err_lsp)))
    )
    cx.checks.add(
        "LSP 启停/预热/诊断/definition-references-hover/越界拒绝 全闭环",
        lsp_ok,
        f"warm={warm}, diags={len(diags)}, ok_lsp={len(ok_lsp)}, err_lsp={len(err_lsp)}",
    )


MCP_LSP_FULL = lib.Scenario(
    "mcp_and_lsp_full",
    "MCP stdio 全协议(工具/资源/Prompt/Elicitation/热增删) + LSP 启停/预热/诊断/导航",
    _run_mcp_and_lsp_full,
    effort="low",
)


SCENARIOS = [
    PERSONA_MEMORY_NOTES_KMS,
    SKILLS_PLUGINS,
    MCP_LSP_FULL,
]
