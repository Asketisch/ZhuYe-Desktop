//! Rollout 记录流累计 Token 用量与缓存状态重构器。

use zhuye_protocol::RolloutRecord;

use crate::stores::types::{TokenPoint, TokenSnapshot, TokenState};

/// 从 rollout 记录流重构会话累计 Token 用量与缓存状态（使切换回历史会话时底栏与检查器仍显示准确命中与用量）。
pub fn tokens_from_rollout(records: &[RolloutRecord]) -> Option<TokenState> {
    let mut meta_model: Option<String> = None;
    let mut out: Option<TokenState> = None;
    for record in records {
        match record {
            RolloutRecord::SessionMeta { model, .. } => {
                if !model.is_empty() {
                    meta_model = Some(model.clone());
                }
            }
            RolloutRecord::TokenCount {
                usage,
                cost_usd,
                model,
                provider,
                ..
            } => {
                let usage = usage.repair_unfolded_cache_segments();
                let snap = TokenSnapshot {
                    input: usage.input_tokens,
                    output: usage.output_tokens,
                    cached: usage.cached_tokens,
                    cache_write: usage.cache_write_tokens,
                    total: usage.total_tokens,
                    cost_usd: *cost_usd,
                };
                let state = out.get_or_insert_with(TokenState::default);
                state.turn = snap;
                state.session_total = state
                    .session_total
                    .saturating_add(u64::from(usage.total_tokens));
                if let Some(cost) = cost_usd {
                    state.session_cost += *cost;
                    state.has_priced_call = true;
                }
                state.last_call_input = usage.input_tokens;
                state.last_call_cached = Some(usage.cached_tokens);
                state.last_call_cache_write = Some(usage.cache_write_tokens);
                if usage.input_tokens > 0 || usage.total_tokens > 0 {
                    let seq = state.history.last().map_or(1, |p| p.seq + 1);
                    state.history.push(TokenPoint {
                        seq,
                        input: usage.input_tokens,
                        cached: usage.cached_tokens,
                        at: 0,
                    });
                    if state.history.len() > 240 {
                        let excess = state.history.len() - 240;
                        state.history.drain(0..excess);
                    }
                }
                if provider.is_some() {
                    state.last_provider = provider.clone();
                }
                if model.is_some() {
                    state.last_model = model.clone();
                }
                let model_key = model
                    .clone()
                    .or_else(|| meta_model.clone())
                    .unwrap_or_else(|| "unknown".to_string());
                let bucket = state.by_model.entry(model_key).or_default();
                bucket.input = bucket.input.saturating_add(u64::from(usage.input_tokens));
                bucket.output = bucket.output.saturating_add(u64::from(usage.output_tokens));
                bucket.cached = bucket.cached.saturating_add(u64::from(usage.cached_tokens));
                bucket.cache_write = bucket
                    .cache_write
                    .saturating_add(u64::from(usage.cache_write_tokens));
                bucket.total = bucket.total.saturating_add(u64::from(usage.total_tokens));
                if let Some(cost) = cost_usd {
                    bucket.cost_usd += *cost;
                    bucket.has_priced_call = true;
                }
                bucket.calls = bucket.calls.saturating_add(1);
            }
            _ => {}
        }
    }
    if let Some(state) = out.as_mut()
        && state.last_model.is_none()
    {
        state.last_model = meta_model;
    }
    out
}
