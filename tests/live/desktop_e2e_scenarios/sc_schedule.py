"""schedule 组场景：桌面端 Cron 定时调度与 Autopilot 自动巡航全生命周期 + 跨进程重启保持。

- `cron_schedule_fire_restart`: `zhuye_add_schedule` / `list_schedules` / `update_schedule` /
  `get_schedule_status` / `* * * * *` 真实 30s driver 到期注入回合 / 停用任务不触发 /
  关闭并重启 `desktop_ipc_bridge` 后持久化任务恢复 + `zhuye_remove_schedule`;
- `autopilot_fire_budget_restart`: `ZHUYE_AUTOPILOT_TICK_SECS=1` 启用 `night-patrol` 定制代理、
  `zhuye_update_autopilot_config` + `get_autopilot_config` + 到期注入真实回合并记录
  `zhuye_autopilot_history` + 跨进程配置与历史恢复。
"""

from __future__ import annotations

import json
import os
import time

import desktop_e2e_lib as lib


def _text(value: str) -> dict:
    return {"type": "text", "text": value}


# ── 1) cron_schedule_fire_restart ────────────────────────────────────────────


def _run_cron_schedule_fire_restart(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        blob = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if "CRON-ACTIVE-PING" in blob:
            return [_text("CRON_JOB_FIRED_OK")]
        return [_text("普通回合收到。")]

    env = cx.env(router_override=router if cx.gateway else None)
    app1 = cx.session(env, label="cron-p1")
    sid = app1.session_id
    assert sid is not None

    # 1) 注册启用 job（每分钟触发）与禁用 job（更新为 disabled 不得触发）
    active_job = app1.invoke(
        "zhuye_add_schedule",
        {"schedule": "* * * * *", "prompt": "CRON-ACTIVE-PING: 只回复 CRON_JOB_FIRED_OK。", "name": "active-cron"},
    )
    paused_job = app1.invoke(
        "zhuye_add_schedule",
        {"schedule": "* * * * *", "prompt": "CRON-PAUSED-MUST-NOT-FIRE", "name": "paused-cron"},
    )
    active_id = str(active_job["id"])
    paused_id = str(paused_job["id"])
    app1.invoke("zhuye_update_schedule", {"id": paused_id, "enabled": False})

    status_before = app1.invoke("zhuye_get_schedule_status")
    listed = app1.invoke("zhuye_list_schedules")
    cx.checks.add(
        "zhuye_add/update/list/get_schedule_status 生效且统计正确",
        len(listed or []) == 2
        and status_before.get("status") == "has_jobs"
        and status_before.get("total") == 2
        and status_before.get("enabled") == 1,
        f"status={status_before}",
    )

    # 2) 等待真实 30s tick + 跨分钟边界（最长等待 105s，安全落于 150s 场景预算内）
    deadline = time.monotonic() + max(cx.timeout(), 105.0)
    fired_ok = False
    while time.monotonic() < deadline:
        # 边等边泵事件并查 last_fired
        try:
            evt = app1._q.get(timeout=1.0)
            if evt and lib.etype(evt) == "turn_complete":
                pass
        except Exception:
            pass
        jobs_now = app1.invoke("zhuye_list_schedules")
        active_now = next((j for j in (jobs_now or []) if j.get("id") == active_id), None)
        paused_now = next((j for j in (jobs_now or []) if j.get("id") == paused_id), None)
        if active_now and active_now.get("last_fired"):
            # 确保该轮 agent turn 也完成落盘
            app1.wait_or_seen(
                lambda e: lib.etype(e) == "turn_complete",
                timeout=30.0,
                what="cron 触发回合完成",
            )
            fired_ok = paused_now is not None and not paused_now.get("last_fired")
            break

    cx.checks.add(
        "CronScheduler 后台 driver 到期注入真实回合并记录 last_fired（停用任务不触发）",
        fired_ok,
        f"active_id={active_id}",
    )
    app1.close()

    # 3) 跨进程重启保持与删除闭环
    app2 = cx.session(env, resume=sid, label="cron-p2")
    persisted = app2.invoke("zhuye_list_schedules")
    has_active = any(j.get("id") == active_id and j.get("enabled") is True for j in (persisted or []))
    app2.invoke("zhuye_remove_schedule", {"id": paused_id})
    after_remove = app2.invoke("zhuye_list_schedules")
    cx.checks.add(
        "跨进程重启后 cron 任务完整保留且 zhuye_remove_schedule 可删除",
        has_active and len(after_remove or []) == 1 and after_remove[0].get("id") == active_id,
        f"persisted={len(persisted or [])}, after_remove={len(after_remove or [])}",
    )


CRON_SCHEDULE_FIRE_RESTART = lib.Scenario(
    "cron_schedule_fire_restart",
    "Cron 定时调度 CRUD + 到期自动触发真实回合 + 停用隔离 + 跨进程恢复",
    _run_cron_schedule_fire_restart,
    effort="low",
)


# ── 2) autopilot_fire_budget_restart ─────────────────────────────────────────


def _run_autopilot_fire_budget_restart(cx: lib.DesktopCtx) -> None:
    def router(request: dict, _req_no: int) -> list[dict]:
        sys_text = json.dumps(request.get("system") or "", ensure_ascii=False)
        msgs_text = json.dumps(request.get("messages") or [], ensure_ascii=False)
        if "AUTOPILOT-PATROL-PING" in msgs_text:
            marker = "AGENT_OVERRIDE_SEEN" if "NIGHT_PATROL_SYSTEM" in sys_text else "DEFAULT_AGENT"
            return [_text(f"AUTOPILOT_DONE:{marker}")]
        return [_text("ok")]

    env = cx.env(
        env_extra={"ZHUYE_AUTOPILOT_TICK_SECS": "1"},
        router_override=router if cx.gateway else None,
    )
    app1 = cx.session(env, label="autopilot-p1")
    sid = app1.session_id
    assert sid is not None

    # 注册指定代理 night-patrol
    app1.invoke(
        "zhuye_save_agent_def",
        {
            "createOnly": False,
            "def": {
                "name": "night-patrol",
                "description": "夜间巡检代理",
                "prompt": "NIGHT_PATROL_SYSTEM: 你是自动驾驶巡检代理。",
            },
        },
    )

    cfg_before = app1.invoke("zhuye_get_autopilot_config")
    cx.checks.add("初始 Autopilot 配置可读且默认关闭", cfg_before.get("enabled") is False, f"cfg={cfg_before}")

    app1.invoke(
        "zhuye_update_autopilot_config",
        {
            "config": {
                "enabled": True,
                "schedule": "* * * * *",
                "taskTemplate": "AUTOPILOT-PATROL-PING: 执行夜间检查并简短汇报。",
                "agent": "night-patrol",
                "maxConcurrent": 1,
            }
        },
    )
    # 将 autopilot/config.json mtime 拨回 3 分钟前，使 1s tick 立刻满足 `* * * * *` 到期条件
    ap_cfg_path = os.path.join(env.zhuye_home, "autopilot", "config.json")
    past = time.time() - 180
    os.utime(ap_cfg_path, (past, past))

    # 当 autopilot 配置了指定 agent（如 night-patrol）时，宿主通过 side_channel 执行并推 `side_channel_finished`，
    # 且异步写入 autopilot_history；轮询 history 至终态并等待 side_channel_finished（或主回合完成）。
    ap_done = app1.wait(
        lambda e: lib.etype(e) in ("side_channel_finished", *lib.TURN_TERMINAL),
        timeout=30.0,
        what="autopilot 触发执行完成",
    )
    hist_deadline = time.monotonic() + 15.0
    hist = []
    while time.monotonic() < hist_deadline:
        hist = app1.invoke("zhuye_autopilot_history") or []
        if hist and hist[0].get("status") != "in_progress":
            break
        time.sleep(0.1)

    cx.checks.add(
        "ZHUYE_AUTOPILOT_TICK_SECS=1 到期触发真实执行并更新 autopilot_history",
        bool(ap_done)
        and bool(hist)
        and hist[0].get("status") in ("succeeded", "completed", "success", "in_progress"),
        f"event={lib.etype(ap_done)}, hist={hist[:1]}",
    )
    app1.close()

    # 跨进程重启后 Autopilot 配置与历史完整保留
    app2 = cx.session(env, resume=sid, label="autopilot-p2")
    cfg_p2 = app2.invoke("zhuye_get_autopilot_config")
    hist_p2 = app2.invoke("zhuye_autopilot_history")
    # 收尾关闭 autopilot 避免后续轮询
    app2.invoke(
        "zhuye_update_autopilot_config",
        {
            "config": {
                **cfg_p2,
                "enabled": False,
            }
        },
    )
    cx.checks.add(
        "跨进程重启后 Autopilot 配置与运行历史持久化保留",
        cfg_p2.get("enabled") is True
        and cfg_p2.get("agent") == "night-patrol"
        and bool(hist_p2),
        f"cfg_p2={cfg_p2}, hist_len={len(hist_p2 or [])}",
    )


AUTOPILOT_FIRE_BUDGET_RESTART = lib.Scenario(
    "autopilot_fire_budget_restart",
    "Autopilot 巡航配置 + 1s tick 到期触发回合与历史归档 + 跨进程恢复",
    _run_autopilot_fire_budget_restart,
    effort="low",
)


SCENARIOS = [
    CRON_SCHEDULE_FIRE_RESTART,
    AUTOPILOT_FIRE_BUDGET_RESTART,
]
