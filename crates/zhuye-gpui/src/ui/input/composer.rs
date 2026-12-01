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

use super::composer_submit::set_textarea_value_at_end;
use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::queue::select_is_turn_running;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::theme::tokens::RADIUS_LG;
use crate::ui::input::pickers::{
    ComposerPickersState, render_bottom_picker_pills, render_composer_top_bar,
};
use crate::ui::input::plus_menu::{render_attachments_strip, render_plus_menu};
use crate::ui::input::popovers::{
    BangRunEntry, render_bang_runs_panel, render_mention_popup, render_plan_approval_bar,
    render_slash_popup,
};
use crate::ui::primitives::{badge_pill, icon_btn_tip, pill_btn, theme, tr, with_tooltip};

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
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendMode {
    Queue,
    Steer,
}

/// 主聊天输入卡片（集成顶栏上下文胶囊、内联附件、命令补全及提交路由）。
pub struct ComposerView {
    pub textarea: Entity<TextareaState>,
    pub(crate) pickers: Entity<ComposerPickersState>,
    pub(crate) attachments: Vec<StagedAttachment>,
    pub(crate) bang_runs: Vec<BangRunEntry>,
    pub(crate) bang_updates: std::sync::Arc<parking_lot::Mutex<Vec<BangRunEntry>>>,
    pub(crate) file_entries: Vec<DirEntry>,
    pub(crate) file_root: String,
    pub(crate) slash_query: Option<String>,
    pub(crate) slash_idx: usize,
    pub(crate) mention_query: Option<String>,
    pub(crate) plus_open: bool,
    pub(crate) send_mode: SendMode,
    pub(crate) history: Vec<String>,
    pub(crate) edit_rewind_turn: Option<String>,
    pub(crate) loaded_draft_key: String,
    pub(crate) worktree_creating: bool,
    pub(crate) pending_clear_after_send: bool,
}

impl ComposerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = tr("composer.placeholder", cx);
        let textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 10)
                .placeholder(placeholder)
        });
        let pickers = cx.new(ComposerPickersState::new);
        // 打开任一选择器时收起 `+` 菜单，并在选择器状态变化时刷新 Composer 视图
        cx.observe(&pickers, |this, ent, cx| {
            if ent.read(cx).active_picker.is_some() && this.plus_open {
                this.plus_open = false;
            }
            cx.notify();
        })
        .detach();
        // 状态库与导航变化时刷新输入区状态徽标、底栏提示与队列计数
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store, |_, _, cx| cx.notify()).detach();
        }
        let nav = crate::ui::nav::NavController::entity(cx);
        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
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
                    this.persist_draft(&val, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { shift, .. } => {
                    let send_on_enter = cx
                        .try_global::<PreferencesStore>()
                        .is_none_or(|p| p.snapshot().ui_prefs.send_on_enter);
                    if send_on_enter && !*shift {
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
            bang_runs: Vec::new(),
            bang_updates: std::sync::Arc::new(parking_lot::Mutex::new(Vec::new())),
            file_entries: Vec::new(),
            file_root: String::new(),
            slash_query: None,
            slash_idx: 0,
            mention_query: None,
            plus_open: false,
            send_mode: SendMode::Queue,
            history: Vec::new(),
            edit_rewind_turn: None,
            loaded_draft_key: String::new(),
            worktree_creating: false,
            pending_clear_after_send: false,
        };
        this.load_workspace_files(cx);
        this
    }
}

impl Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.pull_bang_updates();
        if self.pending_clear_after_send {
            self.pending_clear_after_send = false;
            self.clear_after_send(window, cx);
        }
        self.sync_draft_on_session_change(window, cx);

        let t = theme(cx);
        let is_running = cx
            .try_global::<AgentStoreHandle>()
            .is_some_and(|h| select_is_turn_running(&h.0.read(cx).state));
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

        let slash_popup = if let Some(q) = &self.slash_query {
            let weak = cx.entity().downgrade();
            render_slash_popup(q, self.slash_idx, &t, cx, move |name, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.slash_query = None;
                    let fill = format!("/{name} ");
                    this.persist_draft(&fill, cx);
                    this.textarea.update(cx, |st, cx| {
                        set_textarea_value_at_end(st, fill, window, cx);
                    });
                    cx.notify();
                });
            })
        } else {
            div().into_any_element()
        };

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
        let t_plus = t.clone();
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
                                            .and_then(|h| h.0.read(cx).state.pending_plan.as_ref())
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
                                            move |idx, _, cx| {
                                                let _ = weak_rm.update(cx, |this, cx| {
                                                    if idx < this.attachments.len() {
                                                        this.attachments.remove(idx);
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
                                                    pill_btn("cancel-edit-turn", tr("common.cancel", cx), false, &t)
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
                                            .child(
                                                Textarea::new(&self.textarea)
                                                    .appearance(false)
                                                    .bordered(false)
                                                    .w_full()
                                                    .min_h(px(88.0)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("comp-bottom-bar")
                                            .debug_selector(|| "comp-bottom-bar".into())
                                            .px(px(10.0))
                                            .pt(px(4.0))
                                            .pb(px(8.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(plus_popover)
                                                    .child(left_pickers),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(right_pickers)
                                                    .child(with_tooltip(
                                                        pill_btn(
                                                            "comp-send-enter",
                                                            if send_on_enter { "⏎" } else { "⌘⏎" },
                                                            false,
                                                            &t,
                                                        )
                                                        .on_click(|_, _, cx| {
                                                            if let Some(p) = cx.try_global::<PreferencesStore>() {
                                                                p.update(|d| d.ui_prefs.send_on_enter = !d.ui_prefs.send_on_enter);
                                                            }
                                                        }),
                                                        tr(
                                                            if send_on_enter {
                                                                "composer.sendLock.off"
                                                            } else {
                                                                "composer.sendLock.on"
                                                            },
                                                            cx,
                                                        ),
                                                    ))
                                                    .when(is_running, |row| {
                                                        row.child(
                                                            pill_btn(
                                                                "comp-mode-steer",
                                                                tr(
                                                                    if self.send_mode == SendMode::Steer {
                                                                        "composer.mode.steer"
                                                                    } else {
                                                                        "composer.mode.queue"
                                                                    },
                                                                    cx,
                                                                ),
                                                                false,
                                                                &t,
                                                            )
                                                            .on_click(cx.listener(|this, _, _, cx| {
                                                                this.send_mode = match this.send_mode {
                                                                    SendMode::Queue => SendMode::Steer,
                                                                    SendMode::Steer => SendMode::Queue,
                                                                };
                                                                cx.notify();
                                                            })),
                                                        )
                                                        .child(
                                                            icon_btn_tip(
                                                                "comp-stop",
                                                                IconName::Square,
                                                                true,
                                                                tr("composer.stop", cx),
                                                                &t,
                                                            )
                                                            .on_click(|_, _, cx| {
                                                                if let (Some(host), Some(h)) = (
                                                                    cx.try_global::<HostRuntime>().cloned(),
                                                                    cx.try_global::<AgentStoreHandle>().cloned(),
                                                                ) {
                                                                    h.0.update(cx, |s, _| {
                                                                        s.interrupt(None, host.agent.clone());
                                                                    });
                                                                }
                                                            }),
                                                        )
                                                    })
                                                    .child(
                                                        pill_btn(
                                                            "comp-send-btn",
                                                            if self.worktree_creating {
                                                                tr("composer.worktree.creating", cx)
                                                            } else if is_running {
                                                                tr(
                                                                    if self.send_mode == SendMode::Steer {
                                                                        "composer.mode.steer"
                                                                    } else {
                                                                        "composer.mode.queue"
                                                                    },
                                                                    cx,
                                                                )
                                                            } else {
                                                                tr("composer.send", cx)
                                                            },
                                                            can_send && !self.worktree_creating,
                                                            &t,
                                                        )
                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                            if can_send && !this.worktree_creating {
                                                                this.submit(window, cx);
                                                            }
                                                        })),
                                                    ),
                                            ),
                                    ),
                            ),
                    ),
            )
    }
}
