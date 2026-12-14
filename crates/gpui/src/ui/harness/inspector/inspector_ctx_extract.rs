//! 从 `AgentState` 提取上下文窗口各类目与明细条目并对齐到已计数总量的归并器。

use std::collections::BTreeMap;

use zhuye_protocol::event_msg::CompositionCategoryId;

use super::inspector_ctx_data::{
    CtxCountState, CtxItem, CtxPart, CtxPartKind, CtxWindowData, compact_part_items,
    headroom_requests, scale_all_parts, scale_item_groups, scale_selected_parts,
};
use super::inspector_ctx_turns::{distribute_tool_schemas, extract_turn_parts};
use crate::stores::types::{AgentState, TokenState, TurnRunStatus};

/// 检查器上下文与概览快照签名，用于过滤纯流式文本 delta 并节流高频条目标记。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct CtxSyncSig {
    pub(crate) streaming: bool,
    pub(crate) turns_len: usize,
    pub(crate) last_items_len: usize,
    pub(crate) context_window_size: Option<u32>,
    pub(crate) session_total: u64,
    pub(crate) last_call_input: u32,
    pub(crate) last_call_cached: Option<u32>,
    pub(crate) history_len: usize,
    pub(crate) comp_updated_at: u64,
    pub(crate) comp_len: usize,
    pub(crate) compactions: usize,
    pub(crate) compactions_saved: u64,
    pub(crate) overview_sig: (usize, usize, usize, usize, usize),
}

impl CtxSyncSig {
    /// 从当前会话状态提取轻量指纹。
    pub(crate) fn capture(state: &AgentState) -> Self {
        let turns = state.turns();
        let streaming = turns
            .last()
            .is_some_and(|t| t.status == TurnRunStatus::Streaming);
        let last_items_len = turns.last().map_or(0, |t| t.items.len());
        let tk = state.tokens();
        let comp = state.context_composition();
        let cmp = state.compactions();
        Self {
            streaming,
            turns_len: turns.len(),
            last_items_len,
            context_window_size: state.context_window_size(),
            session_total: tk.map_or(0, |t| t.session_total),
            last_call_input: tk.map_or(0, |t| t.last_call_input),
            last_call_cached: tk.and_then(|t| t.last_call_cached),
            history_len: tk.map_or(0, |t| t.history.len()),
            comp_updated_at: comp.map_or(0, |c| c.updated_at),
            comp_len: comp.map_or(0, |c| c.categories.len()),
            compactions: cmp.count,
            compactions_saved: cmp.tokens_saved,
            overview_sig: (
                state.blocking_takeover_count(),
                state.mcp_servers().len(),
                state.lsp_servers().len(),
                state.todos().len(),
                state.last_error().map_or(0, str::len),
            ),
        }
    }

    /// 判断两份签名之间是否仅发生高频条数变化（可安全节流合并）。
    pub(crate) fn only_streaming_items_changed(&self, prev: Self) -> bool {
        self.streaming
            && prev.streaming
            && self.turns_len == prev.turns_len
            && self.context_window_size == prev.context_window_size
            && self.session_total == prev.session_total
            && self.last_call_input == prev.last_call_input
            && self.last_call_cached == prev.last_call_cached
            && self.history_len == prev.history_len
            && self.comp_updated_at == prev.comp_updated_at
            && self.comp_len == prev.comp_len
            && self.compactions == prev.compactions
            && self.compactions_saved == prev.compactions_saved
            && self.overview_sig == prev.overview_sig
    }
}

/// 从 `AgentState` 归纳并校准上下文窗口完整数据；若会话尚无上下文与窗口信息返回 `None`。
pub fn build_context_window_data(
    state: &AgentState,
    window_tokens: Option<u32>,
    session_title: &str,
) -> Option<CtxWindowData> {
    let win_u64 = u64::from(window_tokens.unwrap_or(0));
    let tk = state.tokens();
    let counted_input = tk.map_or(0, TokenState::current_context_input);
    let is_live = state
        .turns()
        .iter()
        .any(|t| t.status == TurnRunStatus::Streaming);
    let comp_cats = state
        .context_composition()
        .map(|c| c.categories.as_slice())
        .unwrap_or(&[]);
    let comp_sum: u64 = comp_cats.iter().map(|c| u64::from(c.tokens)).sum();

    if win_u64 == 0 && counted_input == 0 && comp_sum == 0 && state.turns().is_empty() {
        return None;
    }

    let count_state = if is_live {
        CtxCountState::Live
    } else if counted_input > 0 {
        CtxCountState::Counted
    } else {
        CtxCountState::Estimated
    };

    let extracted = extract_turn_parts(state);
    let raw_files = extracted.files;
    let raw_results = extracted.results;
    let raw_chat = extracted.chat;
    let raw_skills = extracted.skills;
    let used_tools = extracted.used_tools;
    let comp_of = |target: CompositionCategoryId| -> u32 {
        comp_cats
            .iter()
            .filter(|c| c.id == target)
            .map(|c| c.tokens)
            .sum()
    };

    let mut parts_map: BTreeMap<CtxPartKind, Vec<CtxItem>> = BTreeMap::new();
    let mut sys_tok = comp_of(CompositionCategoryId::SystemPrompt);
    let mut tool_schema_tok = comp_of(CompositionCategoryId::ToolSchemas);
    let mcp_tok = comp_of(CompositionCategoryId::McpTools);
    let skills_tok = comp_of(CompositionCategoryId::Skills);
    let mut mem_tok = comp_of(CompositionCategoryId::Memory);
    let messages_comp = comp_of(CompositionCategoryId::Messages);

    let turn_msg_sum: u32 = raw_files
        .iter()
        .chain(raw_results.iter())
        .chain(raw_chat.iter())
        .map(|it| it.tokens)
        .sum();

    // 当上游尚未发射 ContextComposition 时，由已计数输入与 Turns 明细推导近似拆分
    if comp_sum == 0 && counted_input > 0 {
        let base_budget = if turn_msg_sum > 0 && counted_input > turn_msg_sum {
            counted_input - turn_msg_sum
        } else if turn_msg_sum == 0 {
            counted_input
        } else {
            (f64::from(counted_input) * 0.28) as u32
        };
        if base_budget > 0 {
            sys_tok = ((f64::from(base_budget)) * 0.36) as u32;
            tool_schema_tok = ((f64::from(base_budget)) * 0.54) as u32;
            mem_tok = base_budget
                .saturating_sub(sys_tok)
                .saturating_sub(tool_schema_tok);
        }
        if turn_msg_sum == 0 && counted_input > base_budget {
            parts_map
                .entry(CtxPartKind::Chat)
                .or_default()
                .push(CtxItem::single("1", "turn", counted_input - base_budget));
        }
    }

    if sys_tok > 0 {
        parts_map.insert(CtxPartKind::System, build_system_items(sys_tok));
    }
    if tool_schema_tok.saturating_add(mcp_tok) > 0 {
        parts_map.insert(
            CtxPartKind::Tools,
            build_tool_items(state, tool_schema_tok, mcp_tok, &used_tools),
        );
    }
    if skills_tok > 0 || !raw_skills.is_empty() {
        let mut s_items = raw_skills;
        if s_items.is_empty() {
            s_items.push(CtxItem::single("skills", "skills", skills_tok));
        } else if skills_tok > 0 {
            scale_item_groups([&mut s_items], skills_tok);
        }
        parts_map.insert(CtxPartKind::Skills, s_items);
    }
    if mem_tok > 0 {
        parts_map.insert(
            CtxPartKind::Memory,
            vec![CtxItem::single("reminders", "reminder", mem_tok)],
        );
    }
    if !raw_files.is_empty() {
        parts_map.insert(CtxPartKind::Files, raw_files);
    }
    if !raw_results.is_empty() {
        parts_map.insert(CtxPartKind::Results, raw_results);
    }
    if !raw_chat.is_empty() {
        parts_map.insert(CtxPartKind::Chat, raw_chat);
    }

    if messages_comp > 0 {
        let msg_kinds = [CtxPartKind::Files, CtxPartKind::Results, CtxPartKind::Chat];
        let raw_msg_sum: u32 = msg_kinds
            .iter()
            .filter_map(|k| parts_map.get(k))
            .flat_map(|v| v.iter())
            .map(|it| it.tokens)
            .sum();
        if raw_msg_sum > 0 {
            scale_selected_parts(&mut parts_map, &msg_kinds, messages_comp);
        } else {
            parts_map.insert(
                CtxPartKind::Chat,
                vec![CtxItem::single("1", "turn", messages_comp)],
            );
        }
    }

    let mut parts: Vec<CtxPart> = CtxPartKind::ALL
        .iter()
        .filter_map(|&kind| {
            let items = compact_part_items(kind, parts_map.remove(&kind)?);
            let sum: u32 = items.iter().map(|it| it.tokens).sum();
            (sum > 0).then_some(CtxPart {
                kind,
                tokens: sum,
                items,
            })
        })
        .collect();

    let raw_total: u32 = parts.iter().map(|p| p.tokens).sum();
    let used_tokens = if counted_input > 0 {
        if raw_total > 0 && raw_total != counted_input {
            scale_all_parts(&mut parts, counted_input);
        }
        u64::from(counted_input)
    } else {
        u64::from(raw_total)
    };

    let (cache_read, cache_total, has_cache_data) =
        tk.map_or((0, 0, false), TokenState::current_cache_metrics);

    let series = tk.map(|t| t.history.clone()).unwrap_or_default();
    let free = win_u64.saturating_sub(used_tokens);
    let headroom = (win_u64 > 0)
        .then(|| headroom_requests(&series, free))
        .flatten();

    let model = tk
        .and_then(|t| t.last_model.clone())
        .or_else(|| state.session().map(|s| s.model.clone()))
        .unwrap_or_default();
    let provider = tk
        .and_then(|t| t.last_provider.clone())
        .or_else(|| state.session().map(|s| s.provider.clone()))
        .unwrap_or_default();
    let sid = state
        .loaded_session_id()
        .map(|s| s.chars().take(12).collect::<String>())
        .unwrap_or_default();
    let mut crumbs = vec!["ZhuYe".to_string()];
    if !session_title.is_empty() {
        crumbs.push(session_title.to_string());
    } else if !sid.is_empty() {
        crumbs.push(format!("#{sid}"));
    }

    Some(CtxWindowData {
        provider,
        model,
        session_crumbs: crumbs.join(" › "),
        count_state,
        used_tokens,
        window_tokens: win_u64,
        turns_count: state.turns().len(),
        cache_read,
        cache_total,
        has_cache_data,
        headroom_requests: headroom,
        compacted_note: state.compactions().count > 0,
        parts,
        series,
    })
}

fn build_system_items(sys_tok: u32) -> Vec<CtxItem> {
    if sys_tok >= 600 {
        let env_t = (sys_tok / 6).max(64);
        vec![
            CtxItem::single("prompt", "", sys_tok - env_t),
            CtxItem::single("environment", "", env_t),
        ]
    } else {
        vec![CtxItem::single("prompt", "", sys_tok)]
    }
}

fn build_tool_items(
    state: &AgentState,
    tool_schema_tok: u32,
    mcp_tok: u32,
    used_tools: &[String],
) -> Vec<CtxItem> {
    let mut items = Vec::new();
    if mcp_tok > 0 {
        if state.mcp_servers().is_empty() {
            items.push(CtxItem::single("mcp", "mcp", mcp_tok));
        } else {
            let total_mcp: usize = state
                .mcp_servers()
                .iter()
                .map(|s| s.tool_count.max(1))
                .sum();
            let mut left = mcp_tok;
            for (i, srv) in state.mcp_servers().iter().enumerate() {
                let share = if i + 1 == state.mcp_servers().len() {
                    left
                } else {
                    let w = (f64::from(mcp_tok) * (srv.tool_count.max(1) as f64)
                        / (total_mcp as f64))
                        .round() as u32;
                    let clamped = w.min(left).max(1);
                    left = left.saturating_sub(clamped);
                    clamped
                };
                items.push(CtxItem {
                    name: srv.name.clone(),
                    tag: "mcp",
                    count: srv.tool_count as u32,
                    tokens: share,
                });
            }
        }
    }
    if tool_schema_tok > 0 {
        items.extend(distribute_tool_schemas(tool_schema_tok, used_tools));
    }
    items
}
