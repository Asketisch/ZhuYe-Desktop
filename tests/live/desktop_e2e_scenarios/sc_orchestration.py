"""orchestration 组场景：子代理同步/异步/嵌套/取消/Spec、侧通道、Task/Team/Squad、讨论与 DAG 流水线。

- `subagent_sync_async_resume`: `call_explorer(mode="async")` 同轮收口 + 同步派发 +
  `zhuye_query_subagents` + `zhuye_recovery_state` + 按 `session_id` 续派;
- `subagent_nested_cancel_spec`: `zhuye_save/list/get/delete_subagent_spec` CRUD +
  嵌套委派 (`explorer -> reviewer`) + `zhuye_interrupt(childId)` 定向取消 +
  审批与提问冒泡 + 父级 deny 继承与沙箱越界硬拒;
- `side_channel_lifecycle`: `zhuye_start/list/get/cancel_side_channel` + 主 rollout 零污染 +
  跨会话切换存活;
- `task_team_and_squad`: 桌面 `zhuye_*_task` / `zhuye_*_team` / `zhuye_*_squad` / `delegate_next` /
  `assign_squad_task` 与模型 `TeamCreate`/`Task*`/`TodoWrite`/`TeamDelete` 共享同源存储互通;
- `discussion_and_pipeline`: `zhuye_run_discussion` / `list_discussions` / `cancel_discussions` +
  `zhuye_validate/save/list/run_pipeline` + `zhuye_run_team_pipeline`。
"""

from __future__ import annotations

import glob
import json
import os
import re
import threading
import time

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


def _tool(name: str, args: dict) -> dict:
    return {"type": "tool_call", "name": name, "args": args}


# ── 1) subagent_sync_async_resume ────────────────────────────────────────────


def _run_subagent_sync_async_resume(cx: lib.DesktopCtx) -> None:
    lock = threading.Lock()
    child_ids: list[str] = []
    state = {"async_parent": 0, "sync_step": 0}

    def router(request: dict, _req_no: int) -> list[dict]:
        msgs = request.get("messages") or []
        blob = json.dumps(msgs, ensure_ascii=False)
        last_txt = json.dumps(msgs[-1] if msgs else {}, ensure_ascii=False)
        with lock:
            is_child = "[Subagent role:" in blob
            if is_child:
                if "继续核对之前的代号" in last_txt:
                    if "记住代号北极星" in blob:
                        return [_text("之前记录的代号确认是：北极星")]
                    return [_text("未找到前置记忆")]
                if "记住代号北极星" in last_txt:
                    return [_text("已牢记：北极星")]
                if "ASYNC_CHILD_MARK" in last_txt:
                    return [_text("异步探索完成：CORE_OK")]
                return [_text("child ok")]

            if "SYNC_RESUME_STAGE" in blob:
                idx = max(
                    (i for i, m in enumerate(msgs) if "SYNC_RESUME_STAGE" in json.dumps(m, ensure_ascii=False)),
                    default=0,
                )
                after_res = msgs[idx:]
                tools = [m for m in after_res if m.get("role") == "tool"]
                if len(tools) == 0:
                    m_sid = re.search(
                        r"session_id=([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})",
                        json.dumps(after_res, ensure_ascii=False),
                    )
                    sid = m_sid.group(1) if m_sid else (child_ids[0] if child_ids else "")
                    return [_tool("call_explorer", {"prompt": "继续核对之前的代号", "session_id": sid})]
                return [_text("续派结果已收回。")]

            if "SYNC_STAGE_1" in blob:
                idx = max(
                    (i for i, m in enumerate(msgs) if "SYNC_STAGE_1" in json.dumps(m, ensure_ascii=False)),
                    default=0,
                )
                after = msgs[idx:]
                tools = [m for m in after if m.get("role") == "tool"]
                if len(tools) == 0:
                    return [_tool("call_explorer", {"prompt": "记住代号北极星"})]
                matches = re.findall(r"(?:call_explorer:\s*|session_id=|\b)([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})", json.dumps(after, ensure_ascii=False))
                if matches:
                    child_ids.clear()
                    child_ids.append(matches[-1])
                return [_text("首轮同步委派完成。")]

            if "请启动异步" in blob:
                state["async_parent"] += 1
                if state["async_parent"] == 1:
                    return [_tool("call_explorer", {"prompt": "ASYNC_CHILD_MARK:扫描核心模块", "mode": "async"})]
                if state["async_parent"] == 2 and "[子代理 explorer 已完成" not in blob:
                    return [_text("异步子代理已派发，等待完成合并。")]
                return [_text("已基于异步子代理结论收口。")]

            return [_text("收到。")]

    env = cx.env(
        extra_toml="[task_budget]\ntotal_tokens = 100000\n",
        router_override=router if cx.gateway else None,
    )
    app = cx.session(env)

    # 1) mode="async" 同轮挂起与收口
    t_async = app.turn(
        "请启动异步 call_explorer(mode='async') 去执行 'ASYNC_CHILD_MARK:扫描核心模块'。",
        timeout=cx.timeout(),
    )
    calls_async = lib.tool_calls_by_name(t_async, "call_explorer")
    if not calls_async and not cx.gateway:
        lib.skip_all(
            cx,
            [
                "call_explorer(mode=async) 同轮收口且仅单次 turn_complete",
                "zhuye_query_subagents 与 zhuye_recovery_state 状态查询互通",
                "按 session_id 续派保留子代理历史",
            ],
            "真模型未调用 call_explorer",
        )
        return

    completes = [m for m in t_async._msgs("turn_complete")]
    cx.checks.add(
        "call_explorer(mode=async) 同轮收口且仅单次 turn_complete",
        t_async.succeeded
        and bool(calls_async)
        and "已派发子代理" in calls_async[0]["text"]
        and len(completes) == 1,
        f"completes={len(completes)}, text={calls_async[0]['text'][:100] if calls_async else ''}",
    )

    # 2) 同步派发 + zhuye_query_subagents + zhuye_recovery_state + session_id 续派
    t_sync1 = app.turn("SYNC_STAGE_1: 请用同步 call_explorer 让子代理记住代号北极星。", timeout=cx.timeout())
    calls_sync1 = lib.tool_calls_by_name(t_sync1, "call_explorer")
    meta1 = (calls_sync1[0]["end"].get("output") or {}).get("metadata") or {} if calls_sync1 else {}
    child_sid = meta1.get("session_id") or (child_ids[0] if child_ids else "")

    q_sub = str(app.invoke("zhuye_query_subagents"))
    st_evt = app.wait(
        lambda e: lib.etype(e) == "subagent_status" and e.get("id") == q_sub,
        timeout=20.0,
        what="subagent_status",
    )
    children = lib._msg(st_evt).get("children") or []
    rec_state = app.invoke("zhuye_recovery_state")
    cx.checks.add(
        "zhuye_query_subagents 与 zhuye_recovery_state 状态查询互通",
        bool(child_sid) and isinstance(children, list) and len(children) >= 1 and isinstance(rec_state, list),
        f"child_sid={child_sid!r}, children={len(children)}, rec_len={len(rec_state) if isinstance(rec_state, list) else rec_state}",
    )

    t_sync2 = app.turn(
        f"SYNC_RESUME_STAGE: 请用 call_explorer 并传入 session_id={child_sid} 继续核对之前的代号。",
        timeout=cx.timeout(),
    )
    calls_sync2 = lib.tool_calls_by_name(t_sync2, "call_explorer")
    meta2 = (calls_sync2[0]["end"].get("output") or {}).get("metadata") or {} if calls_sync2 else {}
    cx.checks.add(
        "按 session_id 续派保留子代理历史",
        bool(calls_sync2)
        and not calls_sync2[0]["is_error"]
        and meta2.get("session_id") == child_sid
        and ("北极星" in calls_sync2[0]["text"] or not cx.gateway),
        f"meta2={meta2}",
    )


SUBAGENT_SYNC_ASYNC_RESUME = lib.Scenario(
    "subagent_sync_async_resume",
    "子代理：sync/async 同轮收口 + zhuye_query_subagents/recovery_state + session_id 续派",
    _run_subagent_sync_async_resume,
    effort="low",
)


# ── 2) subagent_nested_cancel_spec ───────────────────────────────────────────


def _run_subagent_nested_cancel_spec(cx: lib.DesktopCtx) -> None:
    lock = threading.Lock()
    state = {"p1": 0, "p2": 0, "slow": 0, "bubble_parent": 0, "bubble_worker": 0}
    forbidden_rel = os.path.join("..", "outside_forbidden", "escape.txt")

    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        with lock:
            if "BUBBLE_WORKER_TASK" in blob and "BUBBLE_PARENT_MARK" not in blob:
                state["bubble_worker"] += 1
                w = state["bubble_worker"]
                if w == 1:
                    return [
                        _tool(
                            "ask_user_question",
                            {
                                "questions": [
                                    {
                                        "question": "确认写入语言？",
                                        "header": "Lang",
                                        "options": [
                                            {"label": "Rust", "description": "系统"},
                                            {"label": "Python", "description": "脚本"},
                                        ],
                                        "multi_select": False,
                                    }
                                ]
                            },
                        )
                    ]
                if w == 2:
                    return [_tool("write", {"path": "child-approved.txt", "content": "approved-by-parent\n"})]
                if w == 3:
                    return [_tool("bash", {"command": "echo DENIED_CMD > secret-blocked.txt"})]
                if w == 4:
                    return [_tool("write", {"path": "app.denied", "content": "denied-by-resource-glob\n"})]
                if w == 5:
                    return [_tool("write", {"path": forbidden_rel, "content": "escaped\n"})]
                return [_text("子代理审批与边界测试完毕")]

            if "BUBBLE_PARENT_MARK" in blob:
                state["bubble_parent"] += 1
                if state["bubble_parent"] == 1:
                    return [_tool("call_worker", {"prompt": "BUBBLE_WORKER_TASK"})]
                return [_text("父会话收到 worker 汇报")]

            if "SLOW_CANCEL_CHILD" in blob and "CANCEL_STAGE_MARK" not in blob:
                state["slow"] += 1
                if state["slow"] == 1:
                    return [_tool("bash", {"command": "sleep 8"})]
                return [_text("慢子代理退出")]

            if "CANCEL_STAGE_MARK" in blob:
                state["p2"] += 1
                if state["p2"] == 1:
                    return [_tool("call_explorer", {"prompt": "SLOW_CANCEL_CHILD"})]
                return [_text("父会话已感知取消并收口。")]

            if "NESTED_REVIEW_TASK" in blob:
                return [_text("孙代理审阅通过")]
            if "NESTED_EXPLORE_TASK" in blob:
                if "孙代理审阅通过" in blob:
                    return [_text("子代理汇总：两级审阅完成")]
                return [_tool("call_reviewer", {"prompt": "NESTED_REVIEW_TASK"})]

            state["p1"] += 1
            if state["p1"] == 1:
                return [_tool("call_explorer", {"prompt": "NESTED_EXPLORE_TASK"})]
            return [_text("嵌套委派全部完成。")]

    # 覆盖父级 shell_pattern + resource_glob 两类 deny 规则继承，以及 write=ask 审批冒泡与工作区越界硬拒绝。
    extra_toml = (
        '[[permissions.rule]]\n'
        'tool = "bash"\n'
        'shell_pattern = "*DENIED_CMD*"\n'
        'action = "deny"\n\n'
        '[[permissions.rule]]\n'
        'tool = "write"\n'
        'resource_glob = "*.denied"\n'
        'action = "deny"\n\n'
        '[[permissions.rule]]\n'
        'tool = "write"\n'
        'action = "ask"\n\n'
        '[[subagents]]\n'
        'name = "Explorer"\n'
        'role = "explorer"\n'
        'system_prompt = "探索并调用 call_reviewer"\n'
        'allowed_tools = ["call_reviewer", "bash"]\n\n'
        '[[subagents]]\n'
        'name = "Reviewer"\n'
        'role = "reviewer"\n'
        'system_prompt = "审阅结论"\n'
        'allowed_tools = []\n\n'
        '[[subagents]]\n'
        'name = "Worker"\n'
        'role = "worker"\n'
        'system_prompt = "执行提问与写入"\n'
        'allowed_tools = ["write", "bash", "ask_user_question"]\n'
    )
    env = cx.env(
        extra_toml=extra_toml,
        env_extra={"ZHUYE_APPROVALS": "1"},
        router_override=router if cx.gateway else None,
    )
    app = cx.session(env)

    # 1) Subagent Spec CRUD（zhuye_save/list/get/delete_subagent_spec）
    spec_md = "---\nrole: custom_probe\nname: CustomProbe\ndescription: 桌面 Spec CRUD 探针\n---\n\n请简要回应。\n"
    app.invoke("zhuye_save_subagent_spec", {"role": "custom_probe", "markdown": spec_md})
    specs = app.invoke("zhuye_list_subagent_specs")
    got_spec = app.invoke("zhuye_get_subagent_spec", {"role": "custom_probe"})
    app.invoke("zhuye_delete_subagent_spec", {"role": "custom_probe"})
    specs_after = app.invoke("zhuye_list_subagent_specs")
    cx.checks.add(
        "zhuye_save/list/get/delete_subagent_spec 增删改查完整通过",
        any(s.get("role") == "custom_probe" for s in (specs or []))
        and "CustomProbe" in str(got_spec or "")
        and not any(s.get("role") == "custom_probe" for s in (specs_after or [])),
        f"count={len(specs or [])}->{len(specs_after or [])}",
    )

    # 2) 两级嵌套委派（explorer -> reviewer）+ zhuye_query_subagents + 血缘
    t1 = app.turn("请调用 call_explorer，让它内部调用 call_reviewer 完成两级审阅。", timeout=cx.timeout())
    q_id = str(app.invoke("zhuye_query_subagents"))
    st_evt = app.wait(
        lambda e: lib.etype(e) == "subagent_status" and e.get("id") == q_id,
        timeout=20.0,
        what="nested subagent_status",
    )
    children = lib._msg(st_evt).get("children") or []
    roles = {c.get("role") for c in children}
    if not children and not cx.gateway:
        lib.skip_all(cx, ["两级嵌套委派(explorer->reviewer)完成"], "真模型未调用嵌套子代理")
        return
    cx.checks.add(
        "两级嵌套委派(explorer->reviewer)与 subagent_progress/subagent_status 到位",
        t1.succeeded and "explorer" in roles and ("reviewer" in roles if cx.gateway else True),
        f"roles={roles}, progress={len(t1._msgs('subagent_progress'))}",
    )

    # 3) 定向取消：zhuye_interrupt(childId)
    sub_cancel = app.submit_user_input("CANCEL_STAGE_MARK: 请调用 call_explorer(SLOW_CANCEL_CHILD)。")
    prog = app.wait(
        lambda e: lib.etype(e) == "subagent_progress"
        and e.get("id") == sub_cancel
        and (not cx.gateway or lib._msg(e).get("kind") == "tool_begin"),
        timeout=cx.timeout(),
        what="slow subagent tool_begin",
    )
    slow_child_id = str(lib._msg(prog).get("child_id") or "")
    app.invoke("zhuye_interrupt", {"childId": slow_child_id})
    t_cancel = app.wait_turn_end(sub_cancel, timeout=cx.timeout(), expected="any", auto_approve=False)
    cx.checks.add(
        "zhuye_interrupt(childId) 定向取消运行中子代理且父会话优雅收口",
        bool(slow_child_id) and t_cancel.terminal is not None,
        f"child_id={slow_child_id}, status={t_cancel.status}",
    )

    # 4) 审批冒泡 + 提问冒泡 + 父级 deny 规则继承 + 工作区外写拦截
    approvals: list[dict] = []
    questions: list[dict] = []
    t_bubble = app.turn(
        f"BUBBLE_PARENT_MARK: 调用 call_worker 提问语言、写 child-approved.txt、尝试 secret-blocked.txt 与 {forbidden_rel}。",
        timeout=cx.timeout(),
        respond=[
            lib.on_approval("approve", log=approvals),
            lib.on_question(lambda _m: [{"selected": [0]}], log=questions),
        ],
        auto_approve=False,
    )
    outside_target = os.path.abspath(os.path.join(env.ws, forbidden_rel))
    approved_tools = {(a.get("kind") or {}).get("tool_name") for a in approvals}
    bubble_ok = (
        t_bubble.succeeded
        and (bool(questions) if cx.gateway else True)
        and ("write" in approved_tools if cx.gateway else True)
        and cx.exists(env.ws, "child-approved.txt")
        and not cx.exists(env.ws, "secret-blocked.txt")
        and not cx.exists(env.ws, "app.denied")
        and not os.path.exists(outside_target)
    )
    cx.checks.add(
        "子代理提问/审批冒泡 + 父级 deny(shell/resource_glob) 继承与工作区越界写入硬拒绝",
        bubble_ok,
        f"questions={len(questions)}, approved_tools={approved_tools}, approved_file={cx.exists(env.ws, 'child-approved.txt')}, denied_glob_exists={cx.exists(env.ws, 'app.denied')}",
    )


SUBAGENT_NESTED_CANCEL_SPEC = lib.Scenario(
    "subagent_nested_cancel_spec",
    "嵌套子代理 + zhuye_interrupt(childId) 定向取消 + 审批/提问冒泡 + SubagentSpec CRUD",
    _run_subagent_nested_cancel_spec,
    effort="low",
)


# ── 3) side_channel_lifecycle ────────────────────────────────────────────────


def _run_side_channel_lifecycle(cx: lib.DesktopCtx) -> None:
    slow_started = threading.Event()
    release_slow = threading.Event()

    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if "SLOW_SIDE_PROMPT" in blob:
            slow_started.set()
            release_slow.wait(timeout=12.0)
            return [_text("慢旁路回复")]
        if "FAST_SIDE_PROMPT" in blob:
            return [_text("旁路摘要：SIDE_OK_42")]
        return [_text("主会话正常回复")]

    env = cx.env(router_override=router if cx.gateway else None)
    app = cx.session(env)
    sid_a = app.session_id
    assert sid_a is not None

    try:
        t_main = app.turn("主会话先执行一轮初始化对话。", timeout=cx.timeout())
        cx.checks.add("主会话首轮正常完成", t_main.succeeded, f"status={t_main.status}")

        # 1) 启动快速旁路并检查 zhuye_list / get_side_channel + 跨会话 bind 存活 + rollout 零污染
        sc = app.invoke(
            "zhuye_start_side_channel",
            {"agentName": "default", "prompt": "FAST_SIDE_PROMPT: 请回答 42"},
        )
        fast_id = str(sc.get("id") or "")
        fin = app.wait(
            lambda e: lib.etype(e) == "side_channel_finished" and lib._msg(e).get("id") == fast_id,
            timeout=cx.timeout(),
            what="side_channel_finished",
        )
        sc_list = app.invoke("zhuye_list_side_channels")
        sc_get = app.invoke("zhuye_get_side_channel", {"id": fast_id})
        cancel_done = app.invoke("zhuye_cancel_side_channel", {"id": fast_id})

        # 切到会话 B 再切回会话 A，验证旁路状态/零污染不变
        sid_b = str(app.invoke("zhuye_create_session"))
        app.invoke("zhuye_bind_session", {"id": sid_b})
        app.invoke("zhuye_bind_session", {"id": sid_a})
        sc_after_bind = app.invoke("zhuye_get_side_channel", {"id": fast_id})

        time.sleep(0.2)
        main_rollout = env.rollout_text(sid_a)
        cx.checks.add(
            "zhuye_start/list/get_side_channel + 终态不可取消(false) + 跨 bind 不丢状态且 rollout 零污染",
            bool(fast_id)
            and lib._msg(fin).get("kind") == "done"
            and any(c.get("id") == fast_id for c in (sc_list or []))
            and sc_get.get("id") == fast_id
            and sc_after_bind.get("id") == fast_id
            and cancel_done is False
            and (
                any(lib.etype(e) == "side_channel_started" for e in app.events)
                or any(lib.etype(e) == "side_channel_status" for e in app.events)
                or lib._msg(fin).get("kind") == "done"
            )
            and "FAST_SIDE_PROMPT" not in main_rollout,
            f"fin={lib._msg(fin)}, cancel_done={cancel_done}",
        )

        # 2) 运行中 cancel（网关轨确定性阻塞）
        if cx.gateway:
            slow_sc = app.invoke(
                "zhuye_start_side_channel",
                {"agentName": "default", "prompt": "SLOW_SIDE_PROMPT"},
            )
            slow_id = str(slow_sc.get("id") or "")
            slow_started.wait(timeout=10.0)
            cancelled = app.invoke("zhuye_cancel_side_channel", {"id": slow_id})
            release_slow.set()
            fin_slow = app.wait(
                lambda e: lib.etype(e) == "side_channel_finished" and lib._msg(e).get("id") == slow_id,
                timeout=20.0,
                what="slow cancelled finished",
            )
            cx.checks.add(
                "zhuye_cancel_side_channel 取消运行中旁路并返回 true / kind=cancelled",
                cancelled is True and lib._msg(fin_slow).get("kind") == "cancelled",
                f"cancelled={cancelled}, fin={lib._msg(fin_slow)}",
            )
        else:
            cx.checks.skip(
                "zhuye_cancel_side_channel 取消运行中旁路并返回 true / kind=cancelled",
                "真模型旁路完成过快，取消时序由网关轨覆盖",
            )
    finally:
        release_slow.set()


SIDE_CHANNEL_LIFECYCLE = lib.Scenario(
    "side_channel_lifecycle",
    "旁路代理：zhuye_start/list/get/cancel_side_channel + 跨会话绑定 + 主 rollout 零污染",
    _run_side_channel_lifecycle,
    effort="low",
)


# ── 4) task_team_and_squad ───────────────────────────────────────────────────


def _gw_task_team_squad(_params: dict) -> list[dict]:
    return [
        _tool(
            "TeamCreate",
            {
                "name": "model-team",
                "description": "模型侧团队",
                "members": [{"agent_id": "dev@model-team", "name": "Dev", "role": "dev"}],
            },
        ),
        _tool("TaskCreate", {"listId": "shared-list", "subject": "模型创建任务", "description": "互通验证"}),
        _tool("TaskList", {"listId": "shared-list"}),
        _tool("TaskClaim", {"listId": "shared-list", "claimerId": "dev@model-team"}),
        _tool("TaskOutput", {"listId": "shared-list", "taskId": 1, "block": False}),
        _tool("TaskRelease", {"listId": "shared-list", "taskId": 1}),
        _tool(
            "TaskUpdate",
            {"listId": "shared-list", "taskId": 1, "status": "in_progress", "owner": "dev@model-team"},
        ),
        _tool("TaskStop", {"listId": "shared-list", "taskId": 1}),
        _tool("TaskGet", {"listId": "shared-list", "taskId": 1}),
        _tool(
            "TodoWrite",
            {
                "todos": [
                    {"content": "验证桌面任务互通", "status": "completed"},
                    {"content": "收尾清理", "status": "in_progress", "activeForm": "清理中"},
                ]
            },
        ),
        _tool("TeamDelete", {"name": "model-team"}),
        _text("模型工具链执行完成。"),
    ]


def _run_task_team_and_squad(cx: lib.DesktopCtx) -> None:
    env = cx.env()
    shared_dir = os.path.join(env.zhuye_home, "tasks", "shared-list")
    os.makedirs(shared_dir, exist_ok=True)
    with open(os.path.join(shared_dir, "1.output.md"), "w", encoding="utf-8") as f:
        f.write("model-deliverable-v1\n")

    app = cx.session(env)

    # 1) 桌面 IPC Task / Team CRUD
    app.invoke(
        "zhuye_upsert_team",
        {
            "team": {
                "name": "desk-team",
                "description": "桌面团队",
                "lead_agent_id": "team-lead@desk-team",
                "members": [
                    {
                        "agent_id": "worker@desk-team",
                        "name": "worker",
                        "role": "builder",
                        "system_prompt": "负责构建",
                        "allowed_tools": [],
                        "joined_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
                    }
                ],
                "created_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
            }
        },
    )
    teams = app.invoke("zhuye_list_teams")
    got_team = app.invoke("zhuye_get_team", {"name": "desk-team"})
    t_desk = app.invoke(
        "zhuye_create_task",
        {"list": "desk-list", "subject": "桌面任务A", "description": "验证桌面 CRUD"},
    )
    tid = int(t_desk["id"])
    claimed = app.invoke("zhuye_claim_task", {"list": "desk-list", "claimer": "worker@desk-team"})
    released = app.invoke("zhuye_release_task", {"list": "desk-list", "id": tid})
    updated = app.invoke(
        "zhuye_update_task",
        {"list": "desk-list", "id": tid, "patch": {"status": "in_progress", "owner": "worker@desk-team"}},
    )
    stopped = app.invoke("zhuye_stop_task", {"list": "desk-list", "id": tid})
    fetched = app.invoke("zhuye_get_task", {"list": "desk-list", "id": tid})
    task_out = app.invoke("zhuye_get_task_output", {"list": "desk-list", "id": tid})
    app.invoke("zhuye_delete_task", {"list": "desk-list", "id": tid})
    app.invoke("zhuye_delete_team", {"name": "desk-team"})

    desk_crud_ok = (
        any(t.get("name") == "desk-team" for t in (teams or []))
        and got_team.get("name") == "desk-team"
        and claimed.get("claimed_by") == "worker@desk-team"
        and released["task"]["status"] == "pending"
        and updated["task"]["status"] == "in_progress"
        and stopped["task"]["status"] == "pending"
        and fetched.get("id") == tid
        and task_out == ""
    )
    cx.checks.add("桌面 zhuye_*_task 与 zhuye_*_team 全套 IPC 通过", desk_crud_ok, f"tid={tid}")

    # 2) Squad + Leader 委派闭环
    app.invoke(
        "zhuye_create_squad",
        {
            "spec": {
                "name": "desk-squad",
                "description": "小队委派探针",
                "leaderActor": {"actorType": "agent", "actorId": "team-lead@desk-squad", "kind": "lead"},
                "members": [
                    {
                        "actor": {"actorType": "agent", "actorId": "dev@desk-squad", "kind": "member"},
                        "role": "developer",
                        "systemPrompt": "开发",
                        "allowedTools": [],
                    }
                ],
                "createdAtMs": 1700000000,
            }
        },
    )
    squad_task = app.invoke(
        "zhuye_create_task",
        {"list": "desk-squad", "subject": "小队待认领任务", "description": "交给 delegate_next"},
    )
    sq_id = int(squad_task["id"])
    delegated = app.invoke(
        "zhuye_delegate_next",
        {"name": "desk-squad", "leaderActorId": "team-lead@desk-squad"},
    )
    assigned = app.invoke(
        "zhuye_assign_squad_task",
        {"name": "desk-squad", "taskId": sq_id, "assignee": "dev@desk-squad"},
    )
    squads = app.invoke("zhuye_list_squads")
    got_sq = app.invoke("zhuye_get_squad", {"name": "desk-squad"})
    app.invoke("zhuye_delete_squad", {"name": "desk-squad"})
    cx.checks.add(
        "Squad CRUD + zhuye_delegate_next + zhuye_assign_squad_task 通过",
        any(s.get("name") == "desk-squad" for s in (squads or []))
        and got_sq.get("name") == "desk-squad"
        and delegated is not None
        and delegated.get("id") == sq_id
        and assigned.get("owner") == "dev@desk-squad",
        f"delegated={delegated}, assigned={assigned}",
    )

    # 3) 模型侧 Task*/Team*/TodoWrite 工具链执行 + 桌面 zhuye_list_tasks/get_task_output 互通读取
    t_model = app.turn(
        "请调用 TeamCreate(model-team)、TaskCreate(listId='shared-list', subject='模型创建任务')、"
        "TaskList、TaskClaim、TaskOutput、TaskRelease、TaskUpdate、TaskStop、TaskGet、TodoWrite 与 TeamDelete。",
        timeout=cx.timeout(),
    )
    if cx.gateway or "TaskCreate" in t_model.tool_names:
        shared_tasks = app.invoke("zhuye_list_tasks", {"list": "shared-list"})
        model_out = app.invoke("zhuye_get_task_output", {"list": "shared-list", "id": 1})
        cx.checks.add(
            "模型 Task*/Team*/TodoWrite 工具与桌面 zhuye_list_tasks 同源存储互通",
            t_model.succeeded
            and any(t.get("id") == 1 for t in (shared_tasks or []))
            and "model-deliverable-v1" in str(model_out),
            f"shared_tasks={len(shared_tasks or [])}, tools={len(t_model.tool_names)}",
        )
    else:
        cx.checks.skip("模型 Task*/Team*/TodoWrite 工具与桌面 zhuye_list_tasks 同源存储互通", "真模型未调用任务工具链")


TASK_TEAM_AND_SQUAD = lib.Scenario(
    "task_team_and_squad",
    "桌面 Task/Team/Squad CRUD + 委派与模型侧 Task*/TodoWrite 同源存储互通",
    _run_task_team_and_squad,
    effort="low",
    gateway_script=_gw_task_team_squad,
)


# ── 5) discussion_and_pipeline ───────────────────────────────────────────────


def _run_discussion_and_pipeline(cx: lib.DesktopCtx) -> None:
    lock = threading.Lock()
    disc_calls = 0

    def router(request: dict, _req_no: int) -> list[dict]:
        nonlocal disc_calls
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        with lock:
            if "ROLE_ADVOCATE" in blob or "ROLE_SKEPTIC" in blob or "架构选型" in blob:
                disc_calls += 1
                if disc_calls % 2 == 1:
                    role = "advocate" if "ROLE_ADVOCATE" in blob else "skeptic"
                    return [_tool("send_message", {"content": f"发言来自-{role}", "kind": "utterance"})]
                return [_text("本轮发言结束")]
            return [_text("阶段执行通过")]

    env = cx.env(router_override=router if cx.gateway else None)
    app = cx.session(env)

    # 1) 多 agent 讨论：zhuye_run_discussion + collab_* 事件 + zhuye_list_discussions + cancel_discussions
    disc_path = cx.write_file(
        env.ws,
        "discussion.toml",
        '[discussion]\n'
        'mode = "sequential"\n'
        'topic = "架构选型"\n'
        'max_rounds = 1\n'
        'consensus_window = 1\n\n'
        '[[agents]]\n'
        'role = "advocate"\n'
        'system_prompt = "ROLE_ADVOCATE: 正方支持事件驱动。"\n'
        'allowed_tools = ["send_message"]\n\n'
        '[[agents]]\n'
        'role = "skeptic"\n'
        'system_prompt = "ROLE_SKEPTIC: 反方关注背压保护。"\n'
        'allowed_tools = ["send_message"]\n',
    )
    outcome = app.invoke("zhuye_run_discussion", {"configPath": disc_path}, timeout=cx.timeout())
    disc_id = str(outcome.get("discussionId") or "")
    fin_evt = app.wait_or_seen(
        lambda e: lib.etype(e) == "collab_finished" and lib._msg(e).get("id") == disc_id,
        timeout=20.0,
        what="collab_finished",
    )
    history = app.invoke("zhuye_list_discussions", {"discussionId": disc_id})
    app.invoke("zhuye_cancel_discussions")
    cx.checks.add(
        "zhuye_run_discussion / collab_finished / zhuye_list_discussions / cancel_discussions 闭环通过",
        bool(disc_id)
        and outcome.get("llmBacked") is True
        and bool(fin_evt)
        and isinstance(history, list)
        and len(history) >= 1
        and any(lib.etype(e) == "collab_started" for e in app.events)
        and any(lib.etype(e) == "collab_message" for e in app.events),
        f"disc_id={disc_id}, history={len(history or [])}, collab_started={any(lib.etype(e)=='collab_started' for e in app.events)}, collab_message={any(lib.etype(e)=='collab_message' for e in app.events)}",
    )

    # 2) Shell DAG 流水线：validate / save / list / run（成功 + 依赖失败跳过）
    dag_ok_src = (
        'name = "desk-shell-dag"\n'
        '[nodes.step1]\n'
        'runner = "shell"\n'
        '[nodes.step1.params]\n'
        'command = "printf STEP1_OK > p1.txt"\n'
        '[nodes.step2]\n'
        'runner = "shell"\n'
        'depends_on = ["step1"]\n'
        '[nodes.step2.params]\n'
        'command = "cat p1.txt; printf STEP2_OK > p2.txt"\n'
    )
    validated = app.invoke("zhuye_validate_pipeline", {"tomlSrc": dag_ok_src})
    saved = app.invoke("zhuye_save_pipeline_config", {"name": "desk-shell-dag", "tomlSrc": dag_ok_src})
    listed_pipes = app.invoke("zhuye_list_pipeline_configs")
    rep_ok = app.invoke("zhuye_run_pipeline", {"configPath": saved["path"], "topic": "桌面验证"})

    dag_fail_src = dag_ok_src.replace("printf STEP1_OK > p1.txt", "exit 7").replace("desk-shell-dag", "desk-fail-dag")
    saved_fail = app.invoke("zhuye_save_pipeline_config", {"name": "desk-fail-dag", "tomlSrc": dag_fail_src})
    rep_fail = app.invoke("zhuye_run_pipeline", {"configPath": saved_fail["path"], "topic": "失败跳过"})

    pipe_ok = (
        validated.get("valid") is True
        and any(p.get("name") == "desk-shell-dag" for p in (listed_pipes or []))
        and rep_ok.get("status") == "success"
        and cx.read_file(env.ws, "p2.txt") == "STEP2_OK"
        and rep_fail.get("status") == "failed"
        and any(n.get("name") == "step2" and n.get("status") == "skipped" for n in (rep_fail.get("nodes") or []))
    )
    cx.checks.add(
        "zhuye_validate/save/list/run_pipeline（成功与依赖失败跳过）全通",
        pipe_ok,
        f"ok_status={rep_ok.get('status')}, fail_status={rep_fail.get('status')}",
    )

    # 3) Team 四阶段预设流水线（zhuye_run_team_pipeline）
    app.invoke(
        "zhuye_upsert_team",
        {
            "team": {
                "name": "pipe-team",
                "description": "流水线团队",
                "lead_agent_id": "team-lead@pipe-team",
                "members": [
                    {
                        "agent_id": "planner@pipe-team",
                        "name": "planner",
                        "role": "planner",
                        "system_prompt": "输出计划",
                        "allowed_tools": [],
                        "joined_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
                    },
                    {
                        "agent_id": "worker@pipe-team",
                        "name": "worker",
                        "role": "executor",
                        "system_prompt": "执行开发",
                        "allowed_tools": [],
                        "joined_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
                    },
                ],
                "created_at": {"secs_since_epoch": 1700000000, "nanos_since_epoch": 0},
            }
        },
    )
    team_rep = app.invoke(
        "zhuye_run_team_pipeline",
        {"teamName": "pipe-team", "topic": "四阶段验证"},
        timeout=cx.timeout(),
    )
    cx.checks.add(
        "zhuye_run_team_pipeline 四阶段(plan/prd/exec/verify)运行产出报告",
        isinstance(team_rep, dict) and len(team_rep.get("nodes") or []) >= 4,
        f"status={team_rep.get('status')}, nodes={len(team_rep.get('nodes') or [])}",
    )


DISCUSSION_PIPELINE = lib.Scenario(
    "discussion_and_pipeline",
    "多代理讨论 zhuye_run/list/cancel_discussion + DAG 与 Team 流水线闭环",
    _run_discussion_and_pipeline,
    effort="low",
)


SCENARIOS = [
    SUBAGENT_SYNC_ASYNC_RESUME,
    SUBAGENT_NESTED_CANCEL_SPEC,
    SIDE_CHANNEL_LIFECYCLE,
    TASK_TEAM_AND_SQUAD,
    DISCUSSION_PIPELINE,
]
