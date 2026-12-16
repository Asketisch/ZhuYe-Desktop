//! 远程会话元信息与未绑定活跃工作区状态辅助模块。

use zhuye_protocol::{Event, EventMsg, Op, RolloutRecord, UserInputItem};

use super::SessionCoordinator;

/// 进程内远程会话摘要，供侧栏在无法扫描远端 `~/.zhuye/sessions/` 时保留与排序远端会话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSessionSummary {
    /// 远端会话 ID（UUID 字符串）。
    pub session_id: String,
    /// 当前会话使用的模型标识。
    pub model: String,
    /// 会话首次建连或恢复的时间戳。
    pub started_at: chrono::DateTime<chrono::Utc>,
    /// 已观测到的消息条数。
    pub message_count: usize,
    /// 首条用户消息提取的会话标题（若尚无用户消息则为 `None`）。
    pub title: Option<String>,
    /// 会话归属远端工作目录。
    pub workspace: Option<String>,
    /// 所属 SSH 主机显示名。
    pub host: String,
}

/// 从 `pre_events` 中提取 `SessionConfigured` 携带的模型名称。
pub(crate) fn extract_model_from_events(events: &[Event]) -> String {
    events
        .iter()
        .find_map(|ev| match &ev.msg {
            EventMsg::SessionConfigured(cfg) => Some(cfg.model.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// 从 `Op::UserInput` 中提取首条非空文本作为远端会话摘要标题（截断 80 字符）。
pub(crate) fn preview_title_from_op(op: &Op) -> Option<String> {
    let Op::UserInput { items, .. } = op else {
        return None;
    };
    let text = items.iter().find_map(|item| match item {
        UserInputItem::Text { text } if !text.trim().is_empty() => Some(text.trim()),
        _ => None,
    })?;
    truncate_title(text)
}

/// 从远端回放记录解析出的轻量会话摘要。
#[derive(Debug, Clone, Default)]
pub(crate) struct RolloutMetaSummary {
    pub(crate) message_count: usize,
    pub(crate) title: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) started_at: Option<chrono::DateTime<chrono::Utc>>,
    pub(crate) workspace: Option<String>,
}

/// 从远端回放记录中提取消息条数、首条标题与元数据（模型/时间/工作目录）。
pub(crate) fn summary_from_rollout(records: &[RolloutRecord]) -> RolloutMetaSummary {
    let mut out = RolloutMetaSummary::default();
    for rec in records {
        match rec {
            RolloutRecord::SessionMeta {
                model: m,
                started_at: sa,
                workspace: ws,
                ..
            } => {
                if !m.trim().is_empty() {
                    out.model = Some(m.clone());
                }
                out.started_at = Some(*sa);
                if ws.as_deref().is_some_and(|w| !w.trim().is_empty()) {
                    out.workspace = ws.clone();
                }
            }
            RolloutRecord::Message { role, content, .. } => {
                out.message_count = out.message_count.saturating_add(1);
                if out.title.is_none()
                    && matches!(role, zhuye_protocol::MessageRole::User)
                    && let Some(t) = preview_rollout_content(content)
                {
                    out.title = truncate_title(&t);
                }
            }
            _ => {}
        }
    }
    out
}

fn preview_rollout_content(content: &serde_json::Value) -> Option<String> {
    if let Some(s) = content.as_str() {
        return Some(s.to_string());
    }
    let arr = content.as_array()?;
    let joined = arr
        .iter()
        .filter_map(|item| item.get("text").and_then(|v| v.as_str()))
        .collect::<Vec<_>>()
        .join(" ");
    (!joined.trim().is_empty()).then_some(joined)
}

fn truncate_title(raw: &str) -> Option<String> {
    let line = raw.lines().next().unwrap_or(raw).trim();
    if line.is_empty() {
        return None;
    }
    Some(line.chars().take(80).collect())
}

impl SessionCoordinator {
    /// 当前前台已绑定远程会话 id（仅在存在激活远端会话时为 `Some`；未绑定远端工作区态为 `None`）。
    pub(crate) fn foreground_remote_session(&self) -> Option<String> {
        self.foreground_remote.lock().clone()
    }

    /// 显式写入前景未绑定远端工作区 `(host_name, remote_cwd)`（同步保留或切换远端目标目录）。
    pub(crate) fn set_foreground_remote_target_ws(&self, ws: Option<(String, String)>) {
        *self.foreground_remote_ws.lock() = ws;
    }

    /// 仅解绑前台远程会话 id，保留 `foreground_remote_ws`（用于同远端工作区点击「新建会话」）。
    pub(crate) fn detach_foreground_remote_session(&self) {
        *self.foreground_remote.lock() = None;
    }

    /// 写入或合并一条远端会话进程内摘要。
    pub(crate) fn upsert_remote_session_meta(&self, summary: RemoteSessionSummary) {
        let mut map = self.remote_sessions_meta.lock();
        if let Some(prev) = map.get_mut(&summary.session_id) {
            if !summary.model.is_empty() {
                prev.model = summary.model;
            }
            prev.message_count = prev.message_count.max(summary.message_count);
            if (prev.title.is_none() || summary.title.is_some())
                && let Some(t) = summary.title
            {
                prev.title = Some(t);
            }
            if summary.workspace.is_some() {
                prev.workspace = summary.workspace;
            }
            if !summary.host.is_empty() {
                prev.host = summary.host;
            }
        } else {
            map.insert(summary.session_id.clone(), summary);
        }
    }

    /// 在向远端提交用户输入时递增消息计数并补全空标题。
    pub(crate) fn touch_remote_session_input(&self, sid: &str, preview_title: Option<&str>) {
        let mut map = self.remote_sessions_meta.lock();
        if let Some(entry) = map.get_mut(sid) {
            entry.message_count = entry.message_count.saturating_add(1);
            if entry.title.is_none()
                && let Some(t) = preview_title.map(str::trim).filter(|s| !s.is_empty())
            {
                entry.title = Some(t.to_string());
            }
        }
    }

    /// 同步更新已登记远端会话的工作目录。
    pub(crate) fn update_remote_session_meta_cwd(&self, sid: &str, new_cwd: String) {
        if let Some(entry) = self.remote_sessions_meta.lock().get_mut(sid) {
            entry.workspace = Some(new_cwd);
        }
    }

    /// 销毁远端会话后同步清除其进程内摘要。
    pub(crate) fn remove_remote_session_meta(&self, sid: &str) {
        self.remote_sessions_meta.lock().remove(sid);
    }

    /// 返回当前全部远端会话摘要快照（按 `started_at` 倒序）。
    pub(crate) fn remote_session_summaries(&self) -> Vec<RemoteSessionSummary> {
        let mut out: Vec<RemoteSessionSummary> =
            self.remote_sessions_meta.lock().values().cloned().collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.started_at));
        out
    }

    /// 查询指定远端会话 ID 对应的 `(host_name, remote_cwd)`。
    pub(crate) fn remote_session_workspace(&self, sid: &str) -> Option<(String, String)> {
        self.remote_sessions_meta
            .lock()
            .get(sid)
            .and_then(|s| s.workspace.clone().map(|ws| (s.host.clone(), ws)))
    }
}
