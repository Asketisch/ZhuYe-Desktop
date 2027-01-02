"""ZhuYe-Desktop 无头全链路端到端场景注册表（15 组 / 66 场景）。"""

from __future__ import annotations

import desktop_e2e_lib as lib
from desktop_e2e_scenarios import (
    sc_compact,
    sc_ext,
    sc_goal,
    sc_guard_hooks,
    sc_interact,
    sc_journeys,
    sc_obs_remote,
    sc_orchestration,
    sc_plan,
    sc_regressions,
    sc_regressions_env,
    sc_reliability,
    sc_schedule,
    sc_sessions,
    sc_tools_ws,
    sc_usage_browser,
    sc_usage_gates,
    sc_usage_orch,
    sc_usage_recover,
    sc_usage_session,
    sc_usage_tools,
)

GROUPS: dict[str, list[lib.Scenario]] = {
    "plan": [
        sc_plan.PLAN_DEV_COMMIT,
        sc_plan.PLAN_REVISE,
        sc_plan.PLAN_READONLY_DYNAMIC,
    ],
    "interact": [
        sc_interact.INTERRUPT_AND_RECOVER,
        sc_interact.STEER_PRIORITIES,
        sc_interact.ASK_USER_ROUNDTRIP,
        sc_interact.APPROVAL_ALLOW_DENY_BUBBLE,
    ],
    "sessions": [
        sc_sessions.SESSION_LIFECYCLE_FULL,
        sc_sessions.BACKGROUND_SESSION_SWITCH,
        sc_sessions.CROSS_PROCESS_RESTART,
    ],
    "compact": sc_compact.SCENARIOS,
    "goal": sc_goal.SCENARIOS,
    "tools_ws": sc_tools_ws.SCENARIOS,
    "orchestration": sc_orchestration.SCENARIOS,
    "schedule": sc_schedule.SCENARIOS,
    "reliability": sc_reliability.SCENARIOS,
    "guard_hooks": sc_guard_hooks.SCENARIOS,
    "ext": sc_ext.SCENARIOS,
    "obs_remote": sc_obs_remote.SCENARIOS,
    "regressions": [
        *sc_regressions.SCENARIOS,
        *sc_regressions_env.SCENARIOS,
    ],
    "usage": [
        *sc_usage_session.SCENARIOS,
        *sc_usage_gates.SCENARIOS,
        *sc_usage_tools.SCENARIOS,
        *sc_usage_browser.SCENARIOS,
        *sc_usage_orch.SCENARIOS,
        *sc_usage_recover.SCENARIOS,
    ],
    "journeys": sc_journeys.SCENARIOS,
}

ALL: list[lib.Scenario] = [sc for group in GROUPS.values() for sc in group]
SCENARIOS: dict[str, lib.Scenario] = {sc.name: sc for sc in ALL}
BY_NAME: dict[str, lib.Scenario] = SCENARIOS
