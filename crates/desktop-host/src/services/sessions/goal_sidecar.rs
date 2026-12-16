//! 会话级 Goal 持久化侧车（`<sessions_base>/_goals/<id>.goal`）。
//!
//! 解决 `GoalModePlugin` 仅驻留内存导致模型报错/切模型重绑/应用重启后目标无法恢复的问题，
//! 同时兼容早期未生成侧车文件的历史会话回退提取（见 `domain::session_import::goal_recovery`）。

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use zhuye_protocol::{GoalState, GoalStatus, RolloutRecord, ThreadId};

/// 落盘在 `_goals/<id>.goal` 的会话目标状态快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedGoalRecord {
    /// 最近一次记录到的 Goal 完整状态快照。
    pub state: GoalState,
    /// 若因错误或限制停下，记录结构化终止/中断码（如 `PROVIDER_ERROR`、`GOAL_TURN_CAP`、`UserInterrupt`）。
    #[serde(default)]
    pub stop_code: Option<String>,
    /// 供用户直观识别的中断或停止原因摘要。
    #[serde(default)]
    pub stop_reason: Option<String>,
    /// 当前目标是否仍处于可恢复状态（`Complete`、`UserExit` 或用户显式放弃后置为 `false`）。
    #[serde(default)]
    pub resumable: bool,
    /// 侧车最后更新时间（UTC）。
    pub updated_at: DateTime<Utc>,
}

/// 读取 `<base>/_goals/<id>.goal`；缺失、符号链接或损坏时返回 `None`。
pub fn read_goal_sidecar(base: &Path, id: ThreadId) -> Option<PersistedGoalRecord> {
    let path = base.join("_goals").join(format!("{id}.goal"));
    if super::sidecar::reject_links(&path).is_err() {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// 查询当前会话磁盘侧车状态：`None` 表示无侧车，`Some(Some(rec))` 可恢复，`Some(None)` 已终结或放弃。
pub fn read_goal_sidecar_state(id: ThreadId) -> Option<Option<PersistedGoalRecord>> {
    let base = crate::session_replay::sessions_base()?;
    read_goal_sidecar(&base, id).map(|rec| rec.resumable.then_some(rec))
}

/// 原子写入 `<base>/_goals/<id>.goal`（经过链接校验）。
pub fn write_goal_sidecar(
    base: &Path,
    id: ThreadId,
    record: &PersistedGoalRecord,
) -> crate::error::HostResult<()> {
    let path = base.join("_goals").join(format!("{id}.goal"));
    super::sidecar::reject_links(&path)?;
    let bytes = serde_json::to_vec(record).map_err(|e| crate::error::HostError {
        msg: format!("serialize goal sidecar failed: {e}"),
    })?;
    super::sidecar::write_session_sidecar(base, id, "goal", &bytes)
        .map_err(crate::error::HostError::from)
}

/// 读取供会话恢复/提示使用的可恢复 Goal 记录（优先读取权威侧车，其次回退解析历史 rollout）。
pub fn load_recoverable_goal(
    base: &Path,
    id: ThreadId,
    records: &[RolloutRecord],
) -> Option<PersistedGoalRecord> {
    if let Some(record) = read_goal_sidecar(base, id) {
        return record.resumable.then_some(record);
    }
    let legacy_state =
        crate::domain::session_import::goal_recovery::extract_legacy_goal_from_records(records)?;
    Some(PersistedGoalRecord {
        state: legacy_state,
        stop_code: Some("legacy_interrupted".into()),
        stop_reason: None,
        resumable: true,
        updated_at: Utc::now(),
    })
}

/// 判断终止码是否属于「模型/网络等意外运行中断」（切模型热重绑时应自动无感保活 Goal）。
pub fn is_transient_interruption_code(stop_code: Option<&str>) -> bool {
    let Some(code) = stop_code else {
        return false;
    };
    !matches!(
        code,
        "UserInterrupt"
            | "UserExit"
            | "Dismissed"
            | "Complete"
            | "legacy_interrupted"
            | "GOAL_TURN_CAP"
            | "GOAL_BLOCKED"
            | "GOAL_NO_PROGRESS"
            | "GOAL_BUDGET_EXCEEDED"
            | "GOAL_VERIFY_FAILED"
    )
}

/// 根据结束原因构造停下后落盘的 Goal 侧车记录。
pub fn paused_record(
    mut state: GoalState,
    stop_code: impl Into<String>,
    stop_reason: Option<String>,
    resumable: bool,
) -> PersistedGoalRecord {
    let code = stop_code.into();
    state.status = match code.as_str() {
        "Complete" => GoalStatus::Complete,
        "GOAL_BUDGET_EXCEEDED" => GoalStatus::BudgetLimited,
        "GOAL_BLOCKED" | "GOAL_NO_PROGRESS" => GoalStatus::Blocked,
        _ => GoalStatus::Paused,
    };
    PersistedGoalRecord {
        state,
        stop_code: Some(code),
        stop_reason,
        resumable,
        updated_at: Utc::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use zhuye_protocol::{MessageRole, TurnId};

    #[test]
    fn sidecar_roundtrips_and_suppresses_legacy_fallback_after_dismissal() {
        let dir = tempdir().unwrap();
        let base = dir.path();
        let id = ThreadId::new();
        let legacy_records = vec![RolloutRecord::message(
            TurnId::new(),
            MessageRole::User,
            serde_json::json!(
                "<system-reminder>[goal continuation]\n\n<objective>修复 bug</objective></system-reminder>"
            ),
        )];

        // 无侧车时：回退识别历史续跑目标。
        let loaded = load_recoverable_goal(base, id, &legacy_records).expect("legacy fallback");
        assert_eq!(loaded.state.goal, "修复 bug");
        assert_eq!(loaded.stop_code.as_deref(), Some("legacy_interrupted"));

        // 写入一次模型报错中止侧车：应识别为暂态错误，支持重绑自动保活。
        let aborted = paused_record(
            loaded.state.clone(),
            "PROVIDER_ERROR",
            Some("404 model removed".into()),
            true,
        );
        write_goal_sidecar(base, id, &aborted).unwrap();
        let reloaded = load_recoverable_goal(base, id, &legacy_records).expect("saved sidecar");
        assert!(is_transient_interruption_code(
            reloaded.stop_code.as_deref()
        ));
        assert_eq!(reloaded.stop_reason.as_deref(), Some("404 model removed"));

        // 用户显式放弃后（resumable = false）：不得再通过遗留提取复活。
        let dismissed = paused_record(loaded.state, "Dismissed", None, false);
        write_goal_sidecar(base, id, &dismissed).unwrap();
        assert!(load_recoverable_goal(base, id, &legacy_records).is_none());
    }
}
