//! 策略控制器合集：图片来源标注、逐会话权限/提示词/思考强度偏好与自动压缩
//! （跨模型组 Failover 决策器见 [`crate::stores::failover`]）。

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;
use zhuye_config::ZhuyeConfig;
use zhuye_protocol::{ApprovalPolicy, PromptSelection, ReasoningEffortMirror};

use crate::i18n::{Locale, t_vars};
use crate::stores::preferences::PreferencesStore;

pub use crate::stores::failover::{
    ErrorSignal, FailoverContext, FailoverDecision, FailoverOutcome, PlanFailoverController,
};

/// 默认自动压缩触发比例（占最大上下文 85%）。
pub const DEFAULT_COMPACT_RATIO: f64 = 0.85;
const COMPACT_RESET_RATIO: f64 = 0.50;
const COMPACT_CHECK_THROTTLE: Duration = Duration::from_secs(30);

// ── 1. 图片附件来源标注（imageProvenance.ts） ────────────────────────────

/// 图片来源通道。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageProvenance {
    Paste,
    Bytes,
    File(String),
}

/// 生成供模型读取并持久化进 JSONL 的图片标注文本块（回放时整块剥离并还原到 `source`）。
pub fn build_image_marker(prov: &ImageProvenance, index: usize, locale: Locale) -> String {
    let n_str = index.to_string();
    let (key, path) = match prov {
        ImageProvenance::Paste => ("composer.imageSource.paste", ""),
        ImageProvenance::Bytes => ("composer.imageSource.bytes", ""),
        ImageProvenance::File(p) => ("composer.imageSource.file", p.as_str()),
    };
    let text = t_vars(key, locale, &[("n", n_str.as_str()), ("path", path)]);
    format!("[{text}]")
}

static IMAGE_MARKER_RE: OnceLock<Regex> = OnceLock::new();

/// 整块判定文本是否为 GUI 注入的图片来源标注。
pub fn is_image_marker_text(text: &str) -> bool {
    let re = IMAGE_MARKER_RE.get_or_init(|| {
        Regex::new(r"^\[(?:图片|Image)\s*#\d+[:：][^\]]*\]$").expect("valid marker regex")
    });
    re.is_match(text.trim())
}

// ── 2. 会话级审批 / 模式 / 提示词 / 思考强度偏好迁移 ─────────────────────

fn session_pref_key(session_id: Option<&str>) -> &str {
    session_id.filter(|s| !s.is_empty()).unwrap_or("new")
}

fn is_new_session_key(key: &str) -> bool {
    key == "new"
}

pub fn read_approval_policy(prefs: &PreferencesStore, session_id: Option<&str>) -> ApprovalPolicy {
    let key = session_pref_key(session_id);
    prefs.read(|d| {
        d.approval_policies
            .get(key)
            .copied()
            .or_else(|| {
                is_new_session_key(key)
                    .then_some(d.last_approval_policy)
                    .flatten()
            })
            .unwrap_or(ApprovalPolicy::Auto)
    })
}

pub fn write_approval_policy(
    prefs: &PreferencesStore,
    session_id: Option<&str>,
    policy: ApprovalPolicy,
) {
    let key = session_pref_key(session_id).to_string();
    prefs.update(|d| {
        d.approval_policies.insert(key, policy);
    });
}

/// 记录最近一次由用户显式选择的审批策略（仅在显式操作处调用，供新建会话默认继承）。
pub fn write_last_approval_policy(prefs: &PreferencesStore, policy: ApprovalPolicy) {
    prefs.update(|d| {
        d.last_approval_policy = Some(policy);
    });
}

/// 会话创建落定后，把预创建 `"new"` 键下的偏好（若缺失则回落 `last_*` 继承值）转正到正式会话 id，且不清空 `last_*`。
pub fn promote_new_session_prefs(prefs: &PreferencesStore, new_session_id: &str) {
    prefs.update(|d| {
        let sid = new_session_id.to_string();
        if let Some(p) = d.approval_policies.remove("new").or(d.last_approval_policy) {
            d.approval_policies.entry(sid.clone()).or_insert(p);
        }
        if let Some(m) = d
            .permission_modes
            .remove("new")
            .or_else(|| d.last_permission_mode.clone())
        {
            d.permission_modes.entry(sid.clone()).or_insert(m);
        }
        if let Some(s) = d
            .prompt_selections
            .remove("new")
            .or_else(|| d.last_prompt_selection.clone())
        {
            d.prompt_selections.entry(sid.clone()).or_insert(s);
        }
        if let Some(e) = d.efforts.remove("new").or(d.last_effort) {
            d.efforts.entry(sid).or_insert(e);
        }
    });
}

pub fn read_permission_preference(
    prefs: &PreferencesStore,
    session_id: Option<&str>,
) -> Option<String> {
    let key = session_pref_key(session_id);
    prefs.read(|d| {
        d.permission_modes.get(key).cloned().or_else(|| {
            is_new_session_key(key)
                .then(|| d.last_permission_mode.clone())
                .flatten()
        })
    })
}

pub fn write_permission_preference(prefs: &PreferencesStore, session_id: Option<&str>, mode: &str) {
    let key = session_pref_key(session_id).to_string();
    prefs.update(|d| {
        d.permission_modes.insert(key, mode.to_string());
    });
}

/// 记录最近一次由用户显式选择的权限模式（忽略临时 `plan` 态，避免后续新会话默认落入规划模式）。
pub fn write_last_permission_mode(prefs: &PreferencesStore, mode: &str) {
    let trimmed = mode.trim();
    if trimmed.is_empty() || trimmed == "plan" {
        return;
    }
    prefs.update(|d| {
        d.last_permission_mode = Some(trimmed.to_string());
    });
}

pub fn read_prompt_selection(
    prefs: &PreferencesStore,
    session_id: Option<&str>,
) -> Option<PromptSelection> {
    let key = session_pref_key(session_id);
    prefs.read(|d| {
        d.prompt_selections.get(key).cloned().or_else(|| {
            is_new_session_key(key)
                .then(|| d.last_prompt_selection.clone())
                .flatten()
        })
    })
}

pub fn write_prompt_selection(
    prefs: &PreferencesStore,
    session_id: Option<&str>,
    selection: PromptSelection,
) {
    let key = session_pref_key(session_id).to_string();
    prefs.update(|d| {
        d.prompt_selections.insert(key, selection);
    });
}

/// 记录最近一次由用户显式选择的提示词配置（供新建会话默认继承）。
pub fn write_last_prompt_selection(prefs: &PreferencesStore, selection: PromptSelection) {
    prefs.update(|d| {
        d.last_prompt_selection = Some(selection);
    });
}

pub fn read_effort_preference(
    prefs: &PreferencesStore,
    session_id: Option<&str>,
) -> Option<ReasoningEffortMirror> {
    let key = session_pref_key(session_id);
    prefs.read(|d| {
        d.efforts
            .get(key)
            .copied()
            .or_else(|| is_new_session_key(key).then_some(d.last_effort).flatten())
    })
}

pub fn write_effort_preference(
    prefs: &PreferencesStore,
    session_id: Option<&str>,
    effort: ReasoningEffortMirror,
) {
    let key = session_pref_key(session_id).to_string();
    prefs.update(|d| {
        d.efforts.insert(key, effort);
    });
}

/// 记录最近一次由用户显式选择的思考强度（供新建会话默认继承）。
pub fn write_last_effort(prefs: &PreferencesStore, effort: ReasoningEffortMirror) {
    prefs.update(|d| {
        d.last_effort = Some(effort);
    });
}

pub fn clear_stale_prompt_selection(prefs: &PreferencesStore, session_id: Option<&str>) {
    let key = session_pref_key(session_id).to_string();
    prefs.update(|d| {
        d.prompt_selections.remove(&key);
    });
}

// ── 3. 按模型窗口自动压缩控制器（autoCompact.ts） ────────────────────────

/// 按当前激活模型组上下文与触发比例评估是否需要提交 `Op::Compact`。
#[derive(Debug, Default)]
pub struct AutoCompactController {
    compacted: bool,
    last_check: Option<Instant>,
    last_identity: String,
}

impl AutoCompactController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 评估本次上报 `input_tokens` 是否触发自动压缩；返回 `true` 时调用方提交 `compact`。
    pub fn should_compact(
        &mut self,
        input_tokens: u32,
        model: Option<&str>,
        window_size: Option<u32>,
        cfg: &ZhuyeConfig,
    ) -> bool {
        if input_tokens == 0 {
            return false;
        }
        let identity = format!(
            "{}:{}",
            model.unwrap_or(""),
            window_size.map_or(String::new(), |n| n.to_string())
        );
        if identity != self.last_identity {
            self.last_identity = identity;
            self.compacted = false;
            self.last_check = None;
        }
        let now = Instant::now();
        if let Some(prev) = self.last_check
            && now.duration_since(prev) < COMPACT_CHECK_THROTTLE
        {
            return false;
        }
        let Some((max_context, ratio)) = resolve_max_context(cfg, model).or_else(|| {
            window_size
                .filter(|&w| w > 0)
                .map(|w| (w, DEFAULT_COMPACT_RATIO))
        }) else {
            return false;
        };
        self.last_check = Some(now);
        let used = f64::from(input_tokens);
        let limit = f64::from(max_context) * ratio;

        if used >= limit {
            if self.compacted {
                return false;
            }
            self.compacted = true;
            return true;
        }
        if used < f64::from(max_context) * COMPACT_RESET_RATIO {
            self.compacted = false;
        }
        false
    }
}

fn resolve_max_context(cfg: &ZhuyeConfig, model_used: Option<&str>) -> Option<(u32, f64)> {
    let group_id = cfg.active.group.as_deref()?;
    let group = cfg.model_group.iter().find(|g| g.id == group_id);
    let prefix = format!("{group_id}/");
    let bare_used = model_used
        .map(|m| m.strip_prefix(&prefix).unwrap_or(m))
        .filter(|m| !m.is_empty());

    let cred_label = cfg.active.credential.as_deref();
    let model = bare_used
        .or_else(|| {
            group.and_then(|g| {
                cred_label
                    .and_then(|lbl| g.credentials.iter().find(|c| c.label == lbl))
                    .and_then(|c| c.model.as_deref())
                    .or(g.model.as_deref())
                    .or_else(|| g.credentials.iter().find_map(|c| c.model.as_deref()))
            })
        })
        .filter(|m| !m.is_empty())?;

    let full_spec = format!("{group_id}/{model}");
    let entries = cfg.context_windows.as_ref()?.entries.clone();
    let max_ctx = entries
        .get(model)
        .or_else(|| entries.get(&full_spec))
        .copied()
        .filter(|&v| v > 0)?;

    let ratio = group
        .and_then(|g| g.auto_compact)
        .filter(|r| r.is_finite() && *r > 0.0 && *r < 1.0)
        .unwrap_or(DEFAULT_COMPACT_RATIO)
        .clamp(0.05, 0.95);
    Some((max_ctx, ratio))
}

/// 解析当前会话生效上下文窗口上限（优先事件上报，其次 `[context_windows]`，再回退内置表）。
pub fn resolve_context_window(
    reported: Option<u32>,
    model_spec: &str,
    cfg: Option<&ZhuyeConfig>,
) -> Option<u32> {
    if let Some(win) = reported.filter(|&w| w > 0) {
        return Some(win);
    }
    let spec = model_spec.trim();
    if let Some(c) = cfg {
        if let Some((win, _)) = resolve_max_context(c, (!spec.is_empty()).then_some(spec)) {
            return Some(win);
        }
        if !spec.is_empty()
            && let Some(win) = c.configured_context_window_for(spec).filter(|&w| w > 0)
        {
            return Some(win);
        }
    }
    (!spec.is_empty())
        .then(|| {
            zhuye_llm::context_window_override_for(spec)
                .or_else(|| zhuye_llm::context_window_for(spec))
        })
        .flatten()
        .filter(|&w| w > 0)
}

/// 从应用全局 `HostRuntime` 与会话状态解析生效上下文窗口（避免多视图重复查找）。
pub fn resolve_app_context_window(
    state: &crate::stores::AgentState,
    fallback_model: &str,
    cx: &gpui_kit::App,
) -> Option<u32> {
    let model_hint = state
        .current
        .tokens
        .as_ref()
        .and_then(|tk| tk.last_model.as_deref())
        .unwrap_or(fallback_model);
    if let Some(host) = cx.try_global::<crate::app::HostRuntime>() {
        host.agent.read_cfg(|cfg| {
            resolve_context_window(state.current.context_window_size, model_hint, Some(cfg))
        })
    } else {
        resolve_context_window(state.current.context_window_size, model_hint, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_marker_detection_handles_zh_and_en() {
        let zh = build_image_marker(&ImageProvenance::Paste, 1, Locale::ZhCn);
        let en = build_image_marker(&ImageProvenance::Bytes, 2, Locale::En);
        assert!(is_image_marker_text(&zh));
        assert!(is_image_marker_text(&en));
        assert!(!is_image_marker_text("plain user text [1]"));
    }
}
