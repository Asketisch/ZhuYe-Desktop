//! 「添加模型 / 编辑模型」原生模态弹窗（对齐设计稿图 3）。

#[path = "model_dialog_advanced.rs"]
mod advanced;
#[path = "model_dialog_state.rs"]
pub mod state;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{IconName, Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::models::ConfiguredModelEntry;

use self::advanced::{label_with_help, render_advanced_section};
use self::state::{DialogSnapshot, ModelDialogState};
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{theme, tr};
use crate::ui::settings::groups_section::GroupsSectionView;

/// 打开「添加模型 / 编辑模型」原生弹窗，保存后回写对应供应商并更新聊天模型列表。
pub fn open_model_editor_dialog(
    groups_entity: WeakEntity<GroupsSectionView>,
    group_id: String,
    editing: Option<ConfiguredModelEntry>,
    window: &mut Window,
    cx: &mut App,
) {
    let prev_enabled = editing.as_ref().is_none_or(|e| e.enabled);
    let orig_id = editing.as_ref().map(|e| e.id.clone());
    let state = cx.new(|cx| ModelDialogState::new(editing.as_ref(), window, cx));
    let title = if editing.is_some() {
        tr("settings.models.editModel", cx)
    } else {
        tr("settings.models.addModel", cx)
    };
    let focused_once = std::cell::Cell::new(true);

    window.open_dialog(cx, move |dialog, window, cx| {
        if focused_once.replace(false) {
            state.focus_handle(cx).focus(window, cx);
        }
        let t = theme(cx);
        let s = state.read(cx).clone_snapshot();
        let in_model_id = state.read(cx).in_model_id.clone();
        let in_context_window = state.read(cx).in_context_window.clone();
        let in_max_output = state.read(cx).in_max_output.clone();
        let in_effort_mapping = state.read(cx).in_effort_mapping.clone();

        let st_reset = state.clone();
        let st_save = state.clone();
        let groups_save = groups_entity.clone();
        let gid_save = group_id.clone();
        let orig_save = orig_id.clone();

        dialog
            .title(title.clone())
            .width(px(520.0))
            .child(render_dialog_body(
                &state,
                &s,
                &in_model_id,
                &in_context_window,
                &in_max_output,
                &in_effort_mapping,
                &t,
                cx,
            ))
            .footer(
                DialogFooter::new()
                    .w_full()
                    .justify_between()
                    .child(
                        Button::new("model-dlg-reset")
                            .ghost()
                            .small()
                            .label(tr("settings.models.resetForm", cx))
                            .on_click(move |_, window, cx| {
                                st_reset.update(cx, |this, cx| this.reset_form(window, cx));
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("model-dlg-cancel")
                                    .ghost()
                                    .label(tr("settings.models.cancel", cx))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("model-dlg-save")
                                    .primary()
                                    .label(tr("settings.models.save", cx))
                                    .on_click(move |_, window, cx| {
                                        let built = st_save.read(cx).build_entry(prev_enabled, cx);
                                        match built {
                                            Ok(entry) => {
                                                let _ = groups_save.update(cx, |view, cx| {
                                                    view.upsert_model_entry(
                                                        &gid_save,
                                                        orig_save.as_deref(),
                                                        entry,
                                                        cx,
                                                    );
                                                });
                                                window.close_dialog(cx);
                                            }
                                            Err(err) => {
                                                st_save.update(cx, |this, cx| {
                                                    this.validation_error = Some(err);
                                                    cx.notify();
                                                });
                                            }
                                        }
                                    }),
                            ),
                    ),
            )
    });
}

#[allow(clippy::too_many_arguments)]
fn render_dialog_body(
    state: &Entity<ModelDialogState>,
    s: &DialogSnapshot,
    in_model_id: &Entity<InputState>,
    in_context_window: &Entity<InputState>,
    in_max_output: &Entity<InputState>,
    in_effort_mapping: &Entity<gpui_kit::component::input::TextareaState>,
    t: &ZhuyeTheme,
    cx: &App,
) -> impl IntoElement {
    let st_smart = state.clone();
    let st_adv = state.clone();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .pb(px(6.0))
        .when_some(s.validation_error.clone(), |el, msg| {
            el.child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.danger_bg)
                    .text_size(px(t.fs_xs))
                    .text_color(t.danger)
                    .child(msg),
            )
        })
        // 智能配置开关行
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label_with_help(
                    "dlg-smart-help",
                    tr("settings.models.smartConfig", cx),
                    tr("settings.models.smartConfigHelp", cx),
                    t,
                ))
                .child(
                    Switch::new("model-dlg-smart-sw")
                        .checked(s.smart_config)
                        .on_change(move |next, window, cx| {
                            st_smart.update(cx, |this, cx| {
                                this.smart_config = *next;
                                if *next {
                                    this.apply_smart_from_input(window, cx);
                                }
                                cx.notify();
                            });
                        }),
                ),
        )
        // 模型 ID
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.fg)
                        .child(tr("settings.models.modelId", cx)),
                )
                .child(Input::new(in_model_id)),
        )
        // 上下文窗口
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label_with_help(
                    "dlg-cw-help",
                    tr("settings.models.contextWindow", cx),
                    tr("settings.models.contextWindowHelp", cx),
                    t,
                ))
                .child(Input::new(in_context_window)),
        )
        // 最大输出 Token
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label_with_help(
                    "dlg-out-help",
                    tr("settings.models.maxOutputTokens", cx),
                    tr("settings.models.maxOutputTokensHelp", cx),
                    t,
                ))
                .child(Input::new(in_max_output)),
        )
        // 可折叠「高级配置」分组头
        .child(
            div()
                .id("model-dlg-adv-toggle")
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(6.0))
                .py(px(2.0))
                .on_click(move |_, _, cx| {
                    st_adv.update(cx, |this, cx| {
                        this.advanced_open = !this.advanced_open;
                        cx.notify();
                    });
                })
                .child(
                    gpui_kit::component::Icon::new(if s.advanced_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .size(px(14.0))
                    .text_color(t.fg_3),
                )
                .child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.fg)
                        .child(tr("settings.models.advancedConfigToggle", cx)),
                ),
        )
        .when(s.advanced_open, |el| {
            el.child(render_advanced_section(state, s, in_effort_mapping, t, cx))
        })
}
