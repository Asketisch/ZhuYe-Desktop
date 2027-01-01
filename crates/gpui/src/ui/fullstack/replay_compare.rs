//! 实时归约与落盘回放的可见内容对照。
//!
//! 实时回合主键是 Submission.id，回放回合主键是 rollout turn_id。
//! 对照前先归一成可见内容序列；已知且批准的差异登记在 [`APPROVED_DIFFS`]。

use crate::stores::replay::turns_from_rollout;
use crate::stores::{Turn, TurnItem, TurnRunStatus};
use zhuye_protocol::RolloutRecord;

/// 已批准、不视为失败的对照差异。新增差异必须先登记再放行，禁止放宽断言。
pub(super) const APPROVED_DIFFS: &[ApprovedDiff] = &[
    ApprovedDiff {
        id: "live_turn_id_is_submission_id",
        reason: "实时归约用 Submission.id 作 turn.id，回放用 rollout turn_id；对照忽略主键本身",
    },
    ApprovedDiff {
        id: "replay_rollout_id_equals_turn_id",
        reason: "回放把 rollout_id 写成与 id 相同；实时侧 rollout_id 来自 TurnStarted.turn_id",
    },
    ApprovedDiff {
        id: "live_only_duration_and_completed_at",
        reason: "duration_ms / completed_at 仅实时路径填写，回放不重建墙钟",
    },
    ApprovedDiff {
        id: "thinking_timestamps_live_only",
        reason: "思考块 started_at / ended_at 是实时时钟，回放记录不含这些时间戳",
    },
    ApprovedDiff {
        id: "streaming_flag_cleared_after_settle",
        reason: "终态后实时 AssistantText.streaming 应为 false，回放恒为 false；对照只看文本",
    },
    ApprovedDiff {
        id: "replay_omits_success_complete_status",
        reason: "成功终态只由实时 TurnComplete 写入 complete_status；回放成功回合保持 None，仅从 promoted disposition 还原非成功状态",
    },
];

/// 一条已批准的实时/回放差异说明。
#[derive(Debug, Clone, Copy)]
pub(super) struct ApprovedDiff {
    pub id: &'static str,
    pub reason: &'static str,
}

/// 回合可见内容：对照时忽略主键与批准差异字段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct VisibleTurn {
    pub key: String,
    pub aborted: bool,
    pub complete_status: Option<String>,
    pub lines: Vec<String>,
}

/// 把实时回合归一：优先用 rollout_id 作为对照键。
pub(super) fn normalize_live_turns(turns: &[Turn]) -> Vec<VisibleTurn> {
    turns.iter().map(normalize_turn).collect()
}

/// 把落盘记录回放后再归一。
pub(super) fn normalize_replayed_records(records: &[RolloutRecord]) -> Vec<VisibleTurn> {
    let (turns, _) = turns_from_rollout(records);
    turns.iter().map(normalize_turn).collect()
}

fn normalize_turn(turn: &Turn) -> VisibleTurn {
    let key = turn
        .rollout_id
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| turn.id.clone());
    VisibleTurn {
        key,
        aborted: turn.status == TurnRunStatus::Aborted,
        complete_status: turn.complete_status.map(|s| format!("{s:?}")),
        lines: visible_lines(&turn.items),
    }
}

fn visible_lines(items: &[TurnItem]) -> Vec<String> {
    let mut lines = Vec::new();
    for item in items {
        match item {
            TurnItem::UserText { text } if !text.trim().is_empty() => {
                lines.push(format!("user:{}", text.trim()));
            }
            TurnItem::AssistantText { text, .. } if !text.trim().is_empty() => {
                lines.push(format!("assistant:{}", text.trim()));
            }
            TurnItem::Thinking { text, .. } if !text.trim().is_empty() => {
                lines.push(format!("thinking:{}", text.trim()));
            }
            TurnItem::ToolCall { tool_name, .. } => {
                lines.push(format!("tool:{tool_name}"));
            }
            TurnItem::ToolOutput { text, is_error, .. } if !text.trim().is_empty() => {
                lines.push(format!("tool_output:{is_error}:{}", text.trim()));
            }
            TurnItem::SystemNote { text } if !text.trim().is_empty() => {
                lines.push(format!("note:{}", text.trim()));
            }
            TurnItem::Error { code, message } => {
                lines.push(format!("error:{code}:{message}"));
            }
            _ => {}
        }
    }
    lines
}

/// 对照实时与回放的可见内容；主键不同已在归一阶段消化。
pub(super) fn assert_live_matches_replay(live: &[VisibleTurn], replayed: &[VisibleTurn]) {
    assert!(
        !APPROVED_DIFFS.is_empty(),
        "实时/回放对照必须登记批准差异，禁止靠放宽断言糊过去"
    );
    for diff in APPROVED_DIFFS {
        assert!(
            !diff.id.is_empty() && !diff.reason.is_empty(),
            "批准差异必须同时给出 id 与原因"
        );
    }
    assert_eq!(
        live.len(),
        replayed.len(),
        "归一后回合数应一致 live={live:?} replay={replayed:?}"
    );
    for (idx, (a, b)) in live.iter().zip(replayed.iter()).enumerate() {
        assert_eq!(
            a.lines, b.lines,
            "第 {idx} 轮可见内容不一致 live={a:?} replay={b:?}"
        );
        assert_eq!(
            a.aborted, b.aborted,
            "第 {idx} 轮中止态不一致 live={a:?} replay={b:?}"
        );
        // 成功终态的 complete_status 差异已登记为批准项；非成功状态仍必须两边一致。
        let success_omitted =
            a.complete_status.as_deref() == Some("Success") && b.complete_status.is_none();
        assert!(
            a.complete_status == b.complete_status || success_omitted,
            "第 {idx} 轮 complete_status 不一致 live={a:?} replay={b:?}"
        );
        assert_eq!(
            a.key, b.key,
            "归一后回合键应对齐 rollout id live={a:?} replay={b:?}"
        );
    }
}
