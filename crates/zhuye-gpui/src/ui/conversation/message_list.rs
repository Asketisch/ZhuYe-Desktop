//! 可滚动消息流容器（用户气泡 / Assistant Markdown 缓存 / Turn 操作簇 / 排队队列条目）。

use std::collections::{HashMap, HashSet};

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled,
    Window, div, prelude::FluentBuilder as _, px,
};

use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::{Turn, TurnRunStatus};
use crate::theme::tokens::{RADIUS_LG, RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::{GroupedTurnBlock, derive_turn_changes, group_turn_items};
use crate::ui::conversation::message_rows::{
    ActivityGroupRenderOpts, ThinkingRenderOpts, TurnChangesCardCtx, render_activity_group,
    render_thinking_block, render_turn_actions, render_turn_changes_card, render_user_attachments,
};
use crate::ui::conversation::queue_strip::render_queued_strip;
use crate::ui::conversation::scroll_follow::MessageScrollFollower;
use crate::ui::primitives::{badge_pill, mini_action_chip, theme, tr, tr_vars};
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
    md_cache: HashMap<String, Entity<MessageMarkdownView>>,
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
        Self {
            scroll_handle: ScrollHandle::new(),
            scroll_follower: MessageScrollFollower::default(),
            expanded_keys: HashSet::new(),
            md_cache: HashMap::new(),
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
        let viewer = cx.new(|cx| DiffViewerView::new(&diff, Some(&path), false, empty, cx));
        self.active_diff = Some((key, viewer));
        cx.notify();
    }

    fn markdown_entity(
        &mut self,
        key: String,
        text: String,
        streaming: bool,
        cx: &mut Context<Self>,
    ) -> Entity<MessageMarkdownView> {
        if let Some(ent) = self.md_cache.get(&key) {
            let need_update = {
                let r = ent.read(cx);
                r.markdown() != text || r.is_streaming() != streaming
            };
            if need_update {
                ent.update(cx, |v, cx| v.set_markdown(&text, streaming, cx));
            }
            return ent.clone();
        }
        let lb = Some(self.lightbox.clone());
        let prefix = key.clone();
        let ent = cx.new(|_| MessageMarkdownView::new(prefix, text, streaming, lb));
        self.md_cache.insert(key, ent.clone());
        ent
    }

    fn render_turn(
        &mut self,
        turn: &Turn,
        is_last: bool,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let blocks = group_turn_items(turn);
        let changes = derive_turn_changes(turn);
        let is_streaming = turn.status == TurnRunStatus::Streaming;
        let is_aborted = turn.status == TurnRunStatus::Aborted;
        let mut rendered_blocks = Vec::new();
        let read_only = self.override_turns.is_some();

        for block in blocks {
            match block {
                GroupedTurnBlock::UserAttachments { attachments } => {
                    rendered_blocks.push(render_user_attachments(
                        &turn.id,
                        &attachments,
                        &self.lightbox,
                        t,
                        cx,
                    ));
                }
                GroupedTurnBlock::UserText { text } => {
                    let copy_txt = text.clone();
                    let edit_tid = turn.id.clone();
                    let edit_cb = self.handlers.on_edit.clone();
                    rendered_blocks.push(
                        div()
                            .w_full()
                            .flex()
                            .justify_end()
                            .child(
                                div()
                                    .max_w(px(620.0))
                                    .px(px(14.0))
                                    .py(px(10.0))
                                    .rounded(px(RADIUS_LG))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.line)
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div().text_size(px(t.fs_base)).text_color(t.fg).child(text),
                                    )
                                    .when(!read_only, |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_end()
                                                .gap(px(4.0))
                                                .child(mini_action_chip(
                                                    format!("copy-u-{}", turn.id),
                                                    tr("common.copy", cx),
                                                    t,
                                                    move |_, cx| {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(
                                                                copy_txt.clone(),
                                                            ),
                                                        );
                                                    },
                                                ))
                                                .when_some(edit_cb, |b, cb| {
                                                    b.child(mini_action_chip(
                                                        format!("edit-u-{}", turn.id),
                                                        tr("common.edit", cx),
                                                        t,
                                                        move |w, cx| cb(edit_tid.clone(), w, cx),
                                                    ))
                                                }),
                                        )
                                    }),
                            )
                            .into_any_element(),
                    );
                }
                GroupedTurnBlock::Thinking {
                    index,
                    text,
                    started_at,
                    ended_at,
                } => {
                    let key = format!("{}:think:{index}", turn.id);
                    let expanded = self.expanded_keys.contains(&key);
                    let key_toggle = key.clone();
                    let weak = cx.entity().downgrade();
                    rendered_blocks.push(render_thinking_block(
                        key,
                        &text,
                        ThinkingRenderOpts {
                            expanded,
                            streaming: is_streaming && ended_at.is_none(),
                            started_at,
                            ended_at,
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
                    let weak = cx.entity().downgrade();
                    rendered_blocks.push(render_activity_group(
                        key,
                        &entries,
                        ActivityGroupRenderOpts {
                            expanded_keys: &self.expanded_keys,
                            turn_streaming: is_streaming,
                            theme: t,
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
                        let key = format!("{}:md:{index}", turn.id);
                        let ent = self.markdown_entity(key, text, streaming, cx);
                        rendered_blocks.push(div().w_full().child(ent).into_any_element());
                    }
                }
                GroupedTurnBlock::SubagentNote { role, text, .. } => {
                    rendered_blocks.push(
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .text_size(px(t.fs_xs))
                            .child(badge_pill(role, t.accent_bg, t.accent, t))
                            .child(div().mt(px(4.0)).text_color(t.fg_2).child(text))
                            .into_any_element(),
                    );
                }
                GroupedTurnBlock::SystemNote { text } => {
                    rendered_blocks.push(
                        div()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_XS))
                            .bg(t.fill)
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(text)
                            .into_any_element(),
                    );
                }
                GroupedTurnBlock::Error { code, message } => {
                    rendered_blocks.push(
                        div()
                            .p(px(10.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.danger_bg)
                            .border_1()
                            .border_color(t.danger.opacity(0.45))
                            .text_size(px(t.fs_sm))
                            .text_color(t.danger)
                            .child(if code.is_empty() {
                                message
                            } else {
                                format!("[{code}] {message}")
                            })
                            .into_any_element(),
                    );
                }
                GroupedTurnBlock::Compaction {
                    removed_messages,
                    before_tokens,
                    after_tokens,
                } => {
                    rendered_blocks.push(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .py(px(4.0))
                            .child(badge_pill(
                                tr_vars(
                                    "chat.compactedSummary",
                                    &[
                                        ("removed", removed_messages.to_string()),
                                        ("before", before_tokens.to_string()),
                                        ("after", after_tokens.to_string()),
                                    ],
                                    cx,
                                ),
                                t.fill,
                                t.fg_3,
                                t,
                            ))
                            .into_any_element(),
                    );
                }
                GroupedTurnBlock::PlanDraft { markdown, .. } => {
                    rendered_blocks.push(
                        div()
                            .p(px(8.0))
                            .rounded(px(RADIUS_MD))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.accent_line)
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_2)
                            .child(tr_vars(
                                "chat.planDraftChars",
                                &[("count", markdown.chars().count().to_string())],
                                cx,
                            ))
                            .into_any_element(),
                    );
                }
            }
        }

        let changes_key = format!("{}:changes", turn.id);
        let changes_open = self.expanded_keys.contains(&changes_key);
        let active_diff_key = self.active_diff.as_ref().map(|(k, _)| k.clone());
        let active_diff_viewer = self.active_diff.as_ref().map(|(_, v)| v.clone());
        let tid_ch = turn.id.clone();
        let tid_diff = turn.id.clone();
        let weak_ch = cx.entity().downgrade();
        let weak_diff = cx.entity().downgrade();
        let changes_card = render_turn_changes_card(
            &turn.id,
            &changes,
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
            .when(!read_only && !is_streaming, |el| {
                el.child(render_turn_actions(
                    &tid_ch,
                    is_last,
                    is_aborted,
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
        let (active_sid, store_turns, queued) = cx
            .try_global::<AgentStoreHandle>()
            .map(|h| {
                let st = &h.0.read(cx).state;
                let active = st.loaded_session_id.clone();
                let q: Vec<_> = st
                    .queued_messages
                    .iter()
                    .filter(|m| {
                        active
                            .as_deref()
                            .is_none_or(|sid| m.session_id.as_deref() == Some(sid))
                    })
                    .cloned()
                    .collect();
                (active, st.turns.clone(), q)
            })
            .unwrap_or_default();

        let (scroll_key, turns) = match &self.override_turns {
            Some(over) => (Some(format!("override:{}", over.len())), over.clone()),
            None => (active_sid, store_turns),
        };
        self.scroll_follower.sync_context(scroll_key, &turns);
        if self.scroll_follower.sync_offsets(
            self.scroll_handle.offset().y,
            self.scroll_handle.max_offset().y,
        ) {
            self.scroll_handle.scroll_to_bottom();
        }

        let total = turns.len();
        let mut turn_views = Vec::with_capacity(total);
        for (idx, turn) in turns.iter().enumerate() {
            turn_views.push(self.render_turn(turn, idx + 1 == total, &t, cx));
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
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, window, _cx| {
                let delta = ev.delta.pixel_delta(window.line_height());
                this.scroll_follower.on_wheel(
                    delta.x,
                    delta.y,
                    this.scroll_handle.offset().y,
                    this.scroll_handle.max_offset().y,
                );
            }))
            .px(px(20.0))
            .py(px(16.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(800.0))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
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
    }
}
