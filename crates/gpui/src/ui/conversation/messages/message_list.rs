//! 可滚动消息流容器（用户气泡 / Assistant Markdown 缓存 / Turn 操作簇 / 排队队列条目）。

use std::collections::{HashMap, HashSet};

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};

use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::Turn;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::conversation::activity::GroupedTurnBlock;
use crate::ui::conversation::message_items::{
    CachedTurnData, render_passive_turn_block, sync_turn_cache,
};
use crate::ui::conversation::message_notices::render_truncated_history_notice;
use crate::ui::conversation::message_rows::{
    ActivityGroupRenderOpts, ThinkingRenderOpts, TurnChangesCardCtx, block_starts_new_phase,
    is_incomplete_turn, render_activity_group, render_incomplete_turn_notice,
    render_thinking_block, render_turn_actions, render_turn_changes_card,
    render_turn_in_progress_row, render_user_attachments, render_user_text_row,
    turn_has_active_indicator,
};
use crate::ui::conversation::question_card::render_history_question_card_for_block;
use crate::ui::conversation::queue_strip::render_queued_strip;
use crate::ui::conversation::scroll_follow::MessageScrollFollower;
use crate::ui::primitives::{theme, tr};
use crate::widgets::browser::live_preview::BrowserLivePreviewView;
use crate::widgets::code_diff::DiffViewerView;
use crate::widgets::markdown::{ImageLightbox, MessageMarkdownView};

/// 以 `turn_id` 为目标的动作回调类型。
pub type TurnTargetCallback = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;
/// 无参回合级动作回调类型（Continue 等）。
pub type TurnActionCallback = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// 消息流操作回调集合（连接父级 `ChatView` 的 Edit/Fork/Rewind/Regenerate/Continue）。
#[derive(Clone, Default)]
pub struct TurnActionHandlers {
    pub on_fork: Option<TurnTargetCallback>,
    pub on_rewind: Option<TurnTargetCallback>,
    pub on_edit: Option<TurnTargetCallback>,
    pub on_regenerate: Option<TurnTargetCallback>,
    pub on_continue: Option<TurnActionCallback>,
}

/// 主聊天消息流实体（保活 Markdown 实体与折叠/Diff 展开状态）。
pub struct MessageListView {
    scroll_handle: ScrollHandle,
    scroll_follower: MessageScrollFollower,
    expanded_keys: HashSet<String>,
    question_card_tabs: HashMap<String, usize>,
    md_cache: HashMap<String, Entity<MessageMarkdownView>>,
    turn_cache: HashMap<String, CachedTurnData>,
    browser_preview: Entity<BrowserLivePreviewView>,
    active_diff: Option<(String, Entity<DiffViewerView>)>,
    lightbox: Entity<ImageLightbox>,
    handlers: TurnActionHandlers,
    override_turns: Option<Vec<Turn>>,
}

impl MessageListView {
    pub fn new(
        lightbox: Entity<ImageLightbox>,
        handlers: TurnActionHandlers,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_global::<I18nState>(|_, cx| cx.notify()).detach();
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
        }
        // `BrowserLivePreviewView` 内部自行订阅浏览器帧流，避免 60FPS 浏览器帧连带重绘整棵对话树。
        let browser_preview = cx.new(|cx| BrowserLivePreviewView::new("chat-act", 148.0, cx));
        Self {
            scroll_handle: ScrollHandle::new(),
            scroll_follower: MessageScrollFollower::default(),
            expanded_keys: HashSet::new(),
            question_card_tabs: HashMap::new(),
            md_cache: HashMap::new(),
            turn_cache: HashMap::new(),
            browser_preview,
            active_diff: None,
            lightbox,
            handlers,
            override_turns: None,
        }
    }

    /// 供只读子代理回放或Traj预览注入自定义回合快照。
    pub fn set_override_turns(&mut self, turns: Option<Vec<Turn>>, cx: &mut Context<Self>) {
        self.override_turns = turns;
        self.scroll_follower.snap_to_bottom();
        cx.notify();
    }

    #[cfg(all(test, feature = "test-support"))]
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll_handle
    }

    #[cfg(all(test, feature = "test-support"))]
    pub fn is_following_bottom(&self) -> bool {
        self.scroll_follower.is_following()
    }

    fn toggle_key(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.expanded_keys.remove(&key) {
            self.expanded_keys.insert(key);
        }
        cx.notify();
    }

    fn toggle_diff(&mut self, turn_id: &str, path: String, diff: String, cx: &mut Context<Self>) {
        let key = format!("{turn_id}:{path}");
        if self.active_diff.as_ref().is_some_and(|(k, _)| k == &key) {
            self.active_diff = None;
            cx.notify();
            return;
        }
        let empty = tr("git.clean", cx);
        let viewer =
            cx.new(|cx| DiffViewerView::new_expanded_inline(&diff, Some(&path), false, empty, cx));
        self.active_diff = Some((key, viewer));
        cx.notify();
    }

    fn markdown_entity(
        &mut self,
        key: String,
        text: &str,
        streaming: bool,
        cx: &mut Context<Self>,
    ) -> Entity<MessageMarkdownView> {
        if let Some(ent) = self.md_cache.get(&key) {
            let need_update = {
                let r = ent.read(cx);
                r.markdown() != text || r.is_streaming() != streaming
            };
            if need_update {
                ent.update(cx, |v, cx| v.set_markdown(text, streaming, cx));
            }
            return ent.clone();
        }
        let lb = Some(self.lightbox.clone());
        let prefix = key.clone();
        let ent = cx.new(|_| MessageMarkdownView::new(prefix, text, streaming, lb));
        self.md_cache.insert(key, ent.clone());
        ent
    }

    fn render_turn_cached(
        &mut self,
        cached: &CachedTurnData,
        is_last: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let blocks = &cached.blocks;
        let changes = &cached.changes;
        let is_streaming = cached.is_streaming;
        let is_aborted = cached.is_aborted;
        let complete_status = cached.complete_status;
        let is_incomplete = is_incomplete_turn(is_aborted, complete_status);
        let turn_id = &cached.turn_id;
        let mut rendered_blocks = Vec::with_capacity(blocks.len());
        let read_only = self.override_turns.is_some();

        let show_tail_in_progress =
            is_streaming && !turn_has_active_indicator(blocks, changes.is_empty(), is_streaming);

        for (idx, block) in blocks.iter().enumerate() {
            if let Some(el) = render_passive_turn_block(block, t, cx) {
                rendered_blocks.push(el);
                continue;
            }
            match block {
                GroupedTurnBlock::UserAttachments { attachments } => {
                    rendered_blocks.push(render_user_attachments(
                        turn_id,
                        attachments,
                        &self.lightbox,
                        t,
                        cx,
                    ));
                }
                GroupedTurnBlock::UserText { text } => {
                    rendered_blocks.push(render_user_text_row(
                        turn_id,
                        text.clone(),
                        read_only,
                        &self.handlers,
                        t,
                        cx,
                    ));
                }
                GroupedTurnBlock::Thinking {
                    index,
                    text,
                    variant,
                    started_at,
                    ended_at,
                } => {
                    let key = format!("{turn_id}:think:{index}");
                    let expanded = self.expanded_keys.contains(&key);
                    let key_toggle = key.clone();
                    let weak = cx.entity().downgrade();
                    rendered_blocks.push(render_thinking_block(
                        key,
                        text,
                        ThinkingRenderOpts {
                            expanded,
                            streaming: is_streaming && ended_at.is_none(),
                            variant: *variant,
                            started_at: *started_at,
                            ended_at: *ended_at,
                            theme: t,
                        },
                        cx,
                        move |_, cx| {
                            let _ =
                                weak.update(cx, |this, cx| this.toggle_key(key_toggle.clone(), cx));
                        },
                    ));
                }
                GroupedTurnBlock::ActivityGroup { key, entries } => {
                    let is_frontier =
                        changes.is_empty() && !blocks[idx + 1..].iter().any(block_starts_new_phase);
                    let weak = cx.entity().downgrade();
                    rendered_blocks.push(render_activity_group(
                        key.clone(),
                        entries,
                        ActivityGroupRenderOpts {
                            expanded_keys: &self.expanded_keys,
                            turn_streaming: is_streaming && is_frontier,
                            theme: t,
                            browser_preview: Some(&self.browser_preview),
                        },
                        cx,
                        move |k, _, cx| {
                            let _ = weak.update(cx, |this, cx| this.toggle_key(k, cx));
                        },
                    ));
                }
                GroupedTurnBlock::AssistantMarkdown {
                    index,
                    text,
                    streaming,
                } => {
                    if !text.is_empty() {
                        let key = format!("{turn_id}:md:{index}");
                        let ent = self.markdown_entity(key, text, *streaming, cx);
                        rendered_blocks.push(div().w_full().child(ent).into_any_element());
                    }
                }
                GroupedTurnBlock::QuestionCard { call_id, .. } => {
                    let active_tab = self.question_card_tabs.get(call_id).copied().unwrap_or(0);
                    let cid_key = call_id.clone();
                    let weak = cx.entity().downgrade();
                    rendered_blocks.push(render_history_question_card_for_block(
                        block,
                        active_tab,
                        t,
                        cx,
                        move |idx, _, cx| {
                            let cid = cid_key.clone();
                            let _ = weak.update(cx, |this, cx| {
                                this.question_card_tabs.insert(cid, idx);
                                cx.notify();
                            });
                        },
                    ));
                }
                GroupedTurnBlock::SubagentNote { .. }
                | GroupedTurnBlock::SystemNote { .. }
                | GroupedTurnBlock::Error { .. }
                | GroupedTurnBlock::Compaction { .. }
                | GroupedTurnBlock::PlanDraft { .. } => {}
            }
        }

        let changes_key = format!("{turn_id}:changes");
        let changes_open = self.expanded_keys.contains(&changes_key);
        let active_diff_key = self.active_diff.as_ref().map(|(k, _)| k.clone());
        let active_diff_viewer = self.active_diff.as_ref().map(|(_, v)| v.clone());
        let tid_ch = turn_id.clone();
        let tid_diff = turn_id.clone();
        let weak_ch = cx.entity().downgrade();
        let weak_diff = cx.entity().downgrade();
        let changes_card = render_turn_changes_card(
            turn_id,
            changes,
            TurnChangesCardCtx {
                expanded: changes_open,
                active_diff_key: active_diff_key.as_deref(),
                diff_viewer: active_diff_viewer,
                theme: t,
            },
            cx,
            move |_, cx| {
                let _ = weak_ch.update(cx, |this, cx| this.toggle_key(changes_key.clone(), cx));
            },
            move |path, diff, _, cx| {
                let _ =
                    weak_diff.update(cx, |this, cx| this.toggle_diff(&tid_diff, path, diff, cx));
            },
        );

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(rendered_blocks)
            .when(!changes.is_empty(), |el| el.child(changes_card))
            .when(show_tail_in_progress, |el| {
                el.child(render_turn_in_progress_row(&tid_ch, t, cx))
            })
            .when(is_incomplete, |el| {
                el.child(render_incomplete_turn_notice(
                    &tid_ch,
                    is_aborted,
                    complete_status,
                    t,
                    cx,
                ))
            })
            .when(!read_only && !is_streaming, |el| {
                el.child(render_turn_actions(
                    &tid_ch,
                    is_last,
                    is_incomplete,
                    &self.handlers,
                    t,
                    cx,
                ))
            })
    }
}

impl Render for MessageListView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let mut turn_order = Vec::new();
        let (queued, history_truncated) = if let Some(over) = self.override_turns.as_deref() {
            self.scroll_follower
                .sync_context(Some(format!("override:{}", over.len())), over);
            sync_turn_cache(&mut self.turn_cache, over, &[], &mut turn_order);
            (Vec::new(), false)
        } else if let Some(h) = cx.try_global::<AgentStoreHandle>() {
            let st = h.0.read(cx).state();
            let active_sid = st.loaded_session_id().map(str::to_owned);
            let q: Vec<_> = crate::stores::queue::select_queued_for_active_session(st)
                .into_iter()
                .cloned()
                .collect();
            let truncated = st.history_truncated();
            let turns = st.turns();
            self.scroll_follower.sync_context(active_sid, turns);
            sync_turn_cache(
                &mut self.turn_cache,
                turns,
                st.workspace_changes(),
                &mut turn_order,
            );
            (q, truncated)
        } else {
            self.scroll_follower.sync_context(None, &[]);
            self.turn_cache.clear();
            (Vec::new(), false)
        };

        if self.scroll_follower.sync_offsets(
            self.scroll_handle.offset().y,
            self.scroll_handle.max_offset().y,
        ) {
            self.scroll_handle.scroll_to_bottom();
            self.scroll_follower.note_snapped(
                self.scroll_handle.offset().y,
                self.scroll_handle.max_offset().y,
            );
        }
        let show_scroll_to_bottom = self.scroll_follower.should_show_scroll_to_bottom(
            self.scroll_handle.offset().y,
            self.scroll_handle.max_offset().y,
        );

        let total = turn_order.len();
        let mut turn_views = Vec::with_capacity(total);
        for (idx, tid) in turn_order.iter().enumerate() {
            if let Some(cached) = self.turn_cache.get(tid).cloned() {
                turn_views.push(self.render_turn_cached(&cached, idx + 1 == total, &t, cx));
            }
        }

        let scroll_list = div()
            .id("zhuye-message-list")
            .debug_selector(|| "zhuye-message-list".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle)
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, cx| {
                let delta = ev.delta.pixel_delta(window.line_height());
                let offset_y = this.scroll_handle.offset().y;
                let max_offset_y = this.scroll_handle.max_offset().y;
                let was_following = this.scroll_follower.is_following();
                let was_visible = this
                    .scroll_follower
                    .should_show_scroll_to_bottom(offset_y, max_offset_y);
                this.scroll_follower
                    .on_wheel(delta.x, delta.y, offset_y, max_offset_y);
                let next_y = (offset_y + delta.y).clamp(-max_offset_y.max(px(0.0)), px(0.0));
                let now_following = this.scroll_follower.is_following();
                let now_visible = this
                    .scroll_follower
                    .should_show_scroll_to_bottom(next_y, max_offset_y);
                if was_following != now_following || was_visible != now_visible {
                    cx.notify();
                }
            }))
            .px(px(if t.compact { 12.0 } else { 20.0 }))
            .py(px(if t.compact { 8.0 } else { 16.0 }))
            .child(
                div()
                    .w_full()
                    .max_w(px(800.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(if t.compact { 8.0 } else { 16.0 }))
                    .children(history_truncated.then(|| render_truncated_history_notice(&t, cx)))
                    .children(turn_views)
                    .child(render_queued_strip(queued, &t, cx)),
            );

        div()
            .id("zhuye-message-list-wrap")
            .relative()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_hidden()
            .child(scroll_list)
            .vertical_scrollbar(&self.scroll_handle)
            .when(show_scroll_to_bottom, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(12.0))
                        .flex()
                        .justify_center()
                        .child(self.render_scroll_to_bottom_btn(&t, cx)),
                )
            })
    }
}

impl MessageListView {
    /// 渲染悬浮于输入框上方的「回到底部」胶囊按钮。
    fn render_scroll_to_bottom_btn(
        &self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = tr("chat.scrollToBottom", cx);
        let fill = t.fill;
        let fg = t.fg;
        div()
            .id("chat-scroll-to-bottom")
            .debug_selector(|| "chat-scroll-to-bottom".into())
            .flex()
            .items_center()
            .gap(px(5.0))
            .h(px(28.0))
            .px(px(11.0))
            .rounded_full()
            .border_1()
            .border_color(t.line_2)
            .bg(t.surface_2)
            .shadow_md()
            .text_size(px(t.fs_xs))
            .text_color(t.fg_2)
            .cursor_pointer()
            .hover(move |s| s.bg(fill).text_color(fg))
            .child(Icon::new(IconName::ArrowDown).size(px(12.0)))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.scroll_follower.snap_to_bottom();
                this.scroll_handle.scroll_to_bottom();
                this.scroll_follower.note_snapped(
                    this.scroll_handle.offset().y,
                    this.scroll_handle.max_offset().y,
                );
                cx.notify();
            }))
    }
}
