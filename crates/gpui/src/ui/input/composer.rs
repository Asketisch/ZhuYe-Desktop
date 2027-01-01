//! 统一 Composer 输入卡渲染主体（双层输入卡 + 附件芯片 + 浮层联动）。

use gpui_kit::base::Popover;
use gpui_kit::component::IconName;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    Anchor, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::files::DirEntry;

use super::composer_bar::{BottomBarProps, render_composer_bottom_bar};
use super::composer_submit::{
    ComposerStoreKey, read_composer_store_key, set_textarea_value_at_end,
};
use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::queue::select_is_turn_running;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::RADIUS_LG;
use crate::ui::input::composer_top_bar::render_composer_top_bar;
use crate::ui::input::pickers::{ComposerPickersState, render_bottom_picker_pills};
use crate::ui::input::plus_menu::{render_attachments_strip, render_plus_menu};
use crate::ui::input::popovers::{
    BangRunEntry, render_bang_runs_panel, render_mention_popup, render_plan_approval_bar,
};
use crate::ui::input::slash_popup::composer_slash_popup;
use crate::ui::primitives::{badge_pill, icon_btn_tip, pill_btn, theme, tr};
use gpui_kit::Focusable as _;

#[derive(Debug, Clone)]
pub enum StagedAttachment {
    File {
        name: String,
        rel_or_abs: String,
    },
    Image {
        name: String,
        mime: String,
        bytes: Vec<u8>,
        data_url: String,
        thumb: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    Queue,
    Steer,
}

/// 主聊天输入卡片（集成顶栏上下文胶囊、内联附件、命令补全及提交路由）。
pub struct ComposerView {
    pub(crate) textarea: Entity<TextareaState>,
    pub(crate) pickers: Entity<ComposerPickersState>,
    pub(super) attachments: Vec<StagedAttachment>,
    pub(super) next_paste_seq: usize,
    pub(super) bang_runs: Vec<BangRunEntry>,
    pub(super) file_entries: Vec<DirEntry>,
    pub(super) file_root: String,
    pub(super) slash_query: Option<String>,
    pub(super) slash_idx: usize,
    pub(super) mention_query: Option<String>,
    pub(super) plus_open: bool,
    pub(super) send_menu_open: bool,
    pub(super) send_mode: SendMode,
    pub(super) edit_rewind_turn: Option<String>,
    pub(super) loaded_draft_key: String,
    pub(super) worktree_creating: bool,
    /// 转向失败后待写回输入区的原文；渲染期拿到 window 再落回输入框。
    pub(super) pending_restore_draft: Option<String>,
    last_store_key: ComposerStoreKey,
}

impl ComposerView {
    /// 全栈用例把发送模式切到转向，避免依赖底栏菜单点击。
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_steer_mode_for_test(&mut self) {
        self.send_mode = SendMode::Steer;
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = tr("composer.placeholder", cx);
        let send_on_enter = cx
            .try_global::<PreferencesStore>()
            .is_none_or(|p| p.snapshot().ui_prefs.send_on_enter);
        let textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 10)
                .placeholder(placeholder)
                .submit_on_enter(send_on_enter)
        });
        let pickers = cx.new(ComposerPickersState::new);
        // 打开任一选择器时收起 `+` 与发送模式菜单，并在选择器状态变化时刷新 Composer 视图
        cx.observe(&pickers, |this, ent, cx| {
            if ent.read(cx).active_picker.is_some() {
                this.plus_open = false;
                this.send_menu_open = false;
            }
            cx.notify();
        })
        .detach();
        // 仅当会话切换、运行态、权限模式、队列或接管卡片等输入卡关心的状态变动时才刷新（忽略高频流式文本增量）
        let initial_store_key =
            if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
                let init = read_composer_store_key(store.read(cx));
                cx.observe_in(&store, window, |this, store, window, cx| {
                    let next = read_composer_store_key(store.read(cx));
                    if next != this.last_store_key {
                        let sid_changed = next.session_id != this.last_store_key.session_id;
                        this.last_store_key = next;
                        if sid_changed {
                            this.sync_draft_on_session_change(window, cx);
                        }
                        cx.notify();
                    }
                })
                .detach();
                init
            } else {
                ComposerStoreKey::default()
            };
        let nav = crate::ui::nav::NavController::entity(cx);
        let mut last_ws_rev = nav.read(cx).workspace_rev;
        cx.observe_in(&nav, window, move |this, nav_ent, window, cx| {
            let rev = nav_ent.read(cx).workspace_rev;
            if rev != last_ws_rev {
                last_ws_rev = rev;
                this.load_workspace_files(cx);
            }
            this.sync_draft_on_session_change(window, cx);
            cx.notify();
        })
        .detach();
        // 语言切换时实时刷新输入框占位提示
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("composer.placeholder", cx);
            this.textarea
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            cx.notify();
        })
        .detach();

        cx.subscribe_in(
            &textarea,
            window,
            |this, ent, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let val = ent.read(cx).value().to_string();
                    this.update_triggers(&val, cx);
                    if this.edit_rewind_turn.is_none() {
                        this.persist_draft(&val, cx);
                    }
                    cx.notify();
                }
                InputEvent::PressEnter { secondary, shift } => {
                    let send_on_enter = cx
                        .try_global::<PreferencesStore>()
                        .is_none_or(|p| p.snapshot().ui_prefs.send_on_enter);
                    if *secondary || (send_on_enter && !*shift) {
                        this.submit(window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        let mut this = Self {
            textarea,
            pickers,
            attachments: Vec::new(),
            next_paste_seq: 1,
            bang_runs: Vec::new(),
            file_entries: Vec::new(),
            file_root: String::new(),
            slash_query: None,
            slash_idx: 0,
            mention_query: None,
            plus_open: false,
            send_menu_open: false,
            send_mode: SendMode::Queue,
            edit_rewind_turn: None,
            loaded_draft_key: String::new(),
            worktree_creating: false,
            pending_restore_draft: None,
            last_store_key: initial_store_key,
        };
        this.load_workspace_files(cx);
        this.sync_draft_on_session_change(window, cx);
        this
    }

    pub(crate) fn set_send_on_enter(
        &mut self,
        send_on_enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = cx.try_global::<PreferencesStore>() {
            p.update(|d| d.ui_prefs.send_on_enter = send_on_enter);
        }
        self.send_menu_open = false;
        self.textarea.update(cx, |st, cx| {
            st.set_submit_on_enter(send_on_enter, cx);
            st.focus_handle(cx).focus(window, cx);
        });
        cx.notify();
    }
}

impl Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(prefill) = crate::ui::nav::NavController::take_pending_composer_prefill(cx) {
            self.persist_draft(&prefill, cx);
            self.textarea.update(cx, |st, cx| {
                set_textarea_value_at_end(st, prefill, window, cx);
                st.focus_handle(cx).focus(window, cx);
            });
        }
        if let Some(restored) = self.pending_restore_draft.take()
            && self.textarea.read(cx).value().trim().is_empty()
        {
            self.persist_draft(&restored, cx);
            self.textarea.update(cx, |st, cx| {
                set_textarea_value_at_end(st, restored, window, cx);
            });
        }
        let t = theme(cx);
        let is_running = cx
            .try_global::<AgentStoreHandle>()
            .is_some_and(|h| select_is_turn_running(h.0.read(cx).state()));
        let send_on_enter = cx
            .try_global::<PreferencesStore>()
            .is_none_or(|p| p.snapshot().ui_prefs.send_on_enter);
        let can_send =
            !self.textarea.read(cx).value().trim().is_empty() || !self.attachments.is_empty();

        let (left_pickers, right_pickers) = render_bottom_picker_pills(&self.pickers, &t, cx);
        let top_bar = render_composer_top_bar(&self.pickers, &t, cx);
        let plan_bar = render_plan_approval_bar(&t, cx);

        let bang_panel = render_bang_runs_panel(&self.bang_runs, &t, cx, {
            let weak = cx.entity().downgrade();
            move |id, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.bang_runs.retain(|r| r.id != id);
                    cx.notify();
                });
            }
        });

        let slash_popup = composer_slash_popup(self, &t, cx);

        let mention_popup = if let Some(q) = &self.mention_query {
            let weak = cx.entity().downgrade();
            render_mention_popup(
                q,
                &self.file_entries,
                &self.file_root,
                &t,
                move |rel, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let cur = this.textarea.read(cx).value().to_string();
                        let next = match cur.rfind('@') {
                            Some(pos) => format!("{}@{rel} ", &cur[..pos]),
                            None => format!("{cur}@{rel} "),
                        };
                        this.mention_query = None;
                        this.persist_draft(&next, cx);
                        this.textarea.update(cx, |st, cx| {
                            set_textarea_value_at_end(st, next, window, cx);
                        });
                        cx.notify();
                    });
                },
            )
        } else {
            div().into_any_element()
        };

        let plus_btn = icon_btn_tip(
            "comp-plus",
            IconName::Plus,
            self.plus_open,
            tr("composer.plus.hint", cx),
            &t,
        )
        .into_any_element();
        let t_plus = t;
        let weak_open = cx.entity().downgrade();
        let weak_menu = cx.entity().downgrade();
        let plus_popover = Popover::new("comp-plus-popover")
            .anchor(Anchor::BottomLeft)
            .offset(px(6.0))
            .open(self.plus_open)
            .on_open_change(move |open, _, cx| {
                let _ = weak_open.update(cx, |this, cx| {
                    this.plus_open = *open;
                    if *open {
                        this.send_menu_open = false;
                        this.pickers.update(cx, |s, cx| s.close(cx));
                    }
                    cx.notify();
                });
            })
            .trigger_with(move |_, _, _| plus_btn)
            .content(move |_, _, cx| {
                let weak_act = weak_menu.clone();
                render_plus_menu(&t_plus, cx, move |act, window, cx| {
                    let _ = weak_act.update(cx, |this, cx| {
                        this.handle_plus_action(act, window, cx);
                    });
                })
            });

        div()
            .id("zhuye-composer-wrap")
            .w_full()
            .flex_shrink_0()
            .flex()
            .justify_center()
            .px(px(16.0))
            .pb(px(12.0))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.stage_paths(paths.paths().to_vec(), false, cx);
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(780.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(slash_popup)
                    .child(mention_popup)
                    .child(
                        div()
                            .rounded(px(RADIUS_LG))
                            .bg(t.surface)
                            .border_1()
                            .border_color(t.line)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(top_bar)
                            .child(
                                div()
                                    .id("comp-card-root")
                                    .debug_selector(|| "comp-card-root".into())
                                    .bg(t.surface_2)
                                    .border_t_1()
                                    .border_color(t.line)
                                    .flex()
                                    .flex_col()
                                    .when(!self.bang_runs.is_empty(), |card| {
                                        card.child(div().px(px(10.0)).pt(px(8.0)).child(bang_panel))
                                    })
                                    .when_some(
                                        cx.try_global::<AgentStoreHandle>()
                                            .and_then(|h| h.0.read(cx).state().pending_plan())
                                            .map(|_| ()),
                                        |card, _| {
                                            card.child(
                                                div().px(px(10.0)).pt(px(8.0)).child(plan_bar),
                                            )
                                        },
                                    )
                                    .when(!self.attachments.is_empty(), |card| {
                                        let weak_rm = cx.entity().downgrade();
                                        card.child(render_attachments_strip(
                                            &self.attachments,
                                            &t,
                                            move |idx, window, cx| {
                                                let _ = weak_rm.update(cx, |this, cx| {
                                                    if idx < this.attachments.len() {
                                                        this.attachments.remove(idx);
                                                        this.textarea.update(cx, |ta, cx| {
                                                            ta.focus_handle(cx).focus(window, cx);
                                                        });
                                                        cx.notify();
                                                    }
                                                });
                                            },
                                        ))
                                    })
                                    .when(self.edit_rewind_turn.is_some(), |card| {
                                        card.child(
                                            div()
                                                .px(px(10.0))
                                                .pt(px(8.0))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(badge_pill(
                                                    tr("composer.editingTurn", cx),
                                                    t.warn_bg,
                                                    t.warn,
                                                    &t,
                                                ))
                                                .child(
                                                    pill_btn(
                                                        "cancel-edit-turn",
                                                        tr("common.cancel", cx),
                                                        false,
                                                        &t,
                                                    )
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.edit_rewind_turn = None;
                                                        this.clear_after_send(window, cx);
                                                    })),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id("comp-input-wrap")
                                            .debug_selector(|| "comp-input-wrap".into())
                                            .w_full()
                                            .min_h(px(88.0))
                                            .flex()
                                            .flex_col()
                                            .map(|el| {
                                                crate::ui::input::slash_popup::attach_slash_key_handlers(el, cx)
                                            })
                                            .capture_action(cx.listener(
                                                |this, _: &gpui_kit::component::input::Paste, _, cx| {
                                                    if cx.read_from_clipboard().is_none()
                                                        && this.handle_clipboard_paste(None, cx)
                                                    {
                                                        cx.stop_propagation();
                                                    }
                                                },
                                            ))
                                            .on_action(cx.listener(Self::handle_os_paste_action))
                                            .child({
                                                let composer_paste = cx.entity().clone();
                                                Textarea::new(&self.textarea)
                                                    .appearance(false)
                                                    .bordered(false)
                                                    .w_full()
                                                    .min_h(px(88.0))
                                                    .on_paste(move |clipboard, _window, cx| {
                                                        composer_paste.update(cx, |this, cx| {
                                                            this.handle_clipboard_paste(
                                                                Some(clipboard),
                                                                cx,
                                                            )
                                                        })
                                                    })
                                            }),
                                    )
                                    .child({
                                        let loaded_sid = cx
                                            .try_global::<AgentStoreHandle>()
                                            .and_then(|h| {
                                                h.0.read(cx)
                                                    .state()
                                                    .loaded_session_id()
                                                    .map(str::to_owned)
                                            });
                                        let live_goal = cx
                                            .try_global::<HostRuntime>()
                                            .filter(|rt| {
                                                loaded_sid.as_deref().is_some_and(|loaded| {
                                                    rt.agent
                                                        .bound_session_id()
                                                        .is_none_or(|bid| bid.to_string() == loaded)
                                                })
                                            })
                                            .and_then(|rt| {
                                                zhuye_desktop_host::services::agent::goal_snapshot(
                                                    &rt.agent,
                                                )
                                            });
                                        let run_control = cx
                                            .try_global::<AgentStoreHandle>()
                                            .map(|h| {
                                                super::composer_run_btn::resolve_composer_run_control(
                                                    h.0.read(cx),
                                                    live_goal.as_ref(),
                                                )
                                            })
                                            .unwrap_or(
                                                super::composer_run_btn::ComposerRunControl::Hidden,
                                            );
                                        render_composer_bottom_bar(
                                            BottomBarProps {
                                                plus_popover: plus_popover.into_any_element(),
                                                left_pickers,
                                                right_pickers,
                                                textarea_focus: self
                                                    .textarea
                                                    .read(cx)
                                                    .focus_handle(cx),
                                                send_on_enter,
                                                send_menu_open: self.send_menu_open,
                                                is_running,
                                                run_control,
                                                is_steer: self.send_mode == SendMode::Steer,
                                                worktree_creating: self.worktree_creating,
                                                can_send,
                                                t: &t,
                                            },
                                            self.bottom_bar_actions(can_send, cx),
                                            cx,
                                        )
                                    }),
                            ),
                    ),
            )
    }
}
