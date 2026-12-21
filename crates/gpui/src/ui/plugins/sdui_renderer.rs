//! Schema-Driven Native UI（`UiNode`）原生 GPUI 渲染器与受控动作分发器。
//!
//! 全部色值、圆角、字号均消费 `ZhuyeTheme`，绝不接受硬编码 hex 色值，
//! 天然与暖石墨亮/暗模式、社区主题包、紧凑密度及 120Hz 重绘保持一致。

use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled, div, px,
};
use zhuye_desktop_host::services;
use zhuye_plugin_api::{UiAction, UiAlign, UiNode, UiTone};

use super::sdui_controls::{
    render_button_node, render_chart_node, render_input_preview, render_kv_list,
    render_progress_node, render_select_node, render_table_node, render_toggle_node,
};
use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::aux_types::ToastKind;
use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, RADIUS_XS, ZhuyeTheme};
use crate::ui::nav::NavController;

fn tone_color(tone: UiTone, t: &ZhuyeTheme) -> Hsla {
    match tone {
        UiTone::Default => t.fg,
        UiTone::Muted => t.fg_3,
        UiTone::Accent => t.accent,
        UiTone::Success => t.ok,
        UiTone::Warning => t.warn,
        UiTone::Danger => t.danger,
    }
}

fn tone_bg(tone: UiTone, t: &ZhuyeTheme) -> Hsla {
    match tone {
        UiTone::Accent => t.accent_bg,
        UiTone::Success => t.ok_bg,
        UiTone::Warning => t.warn_bg,
        UiTone::Danger => t.danger_bg,
        _ => t.fill,
    }
}

/// 渲染任意 `UiNode` 节点为原生 GPUI 元素（稳定域名派生 `ElementId`）。
pub fn render_ui_node(
    plugin_id: &str,
    view_id: &str,
    node: &UiNode,
    t: &ZhuyeTheme,
) -> AnyElement {
    let elem_id = ElementId::Name(format!("ext-ui:{plugin_id}:{view_id}:{}", node.node_id()).into());
    match node {
        UiNode::Column {
            gap,
            padding,
            align,
            children,
            ..
        } => {
            let mut el = div()
                .id(elem_id)
                .flex()
                .flex_col()
                .gap(px(*gap))
                .p(px(*padding));
            el = match align {
                UiAlign::Center => el.items_center(),
                UiAlign::End => el.items_end(),
                UiAlign::Start => el.items_start(),
                UiAlign::Stretch => el.w_full(),
            };
            for c in children {
                el = el.child(render_ui_node(plugin_id, view_id, c, t));
            }
            el.into_any_element()
        }
        UiNode::Row {
            gap,
            padding,
            align,
            wrap,
            children,
            ..
        } => {
            let mut el = div()
                .id(elem_id)
                .flex()
                .flex_row()
                .gap(px(*gap))
                .p(px(*padding));
            if *wrap {
                el = el.flex_wrap();
            }
            el = match align {
                UiAlign::Center => el.items_center(),
                UiAlign::End => el.items_end(),
                UiAlign::Start => el.items_start(),
                UiAlign::Stretch => el.items_stretch(),
            };
            for c in children {
                el = el.child(render_ui_node(plugin_id, view_id, c, t));
            }
            el.into_any_element()
        }
        UiNode::Scroll { child, .. } => div()
            .id(elem_id)
            .flex_1()
            .w_full()
            .overflow_hidden()
            .child(render_ui_node(plugin_id, view_id, child, t))
            .into_any_element(),
        UiNode::Card {
            title,
            description,
            children,
            ..
        } => {
            let mut card = div()
                .id(elem_id)
                .w_full()
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(8.0));
            if let Some(title_text) = title {
                card = card.child(
                    div()
                        .text_size(px(t.fs_sm))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(t.fg)
                        .child(title_text.clone()),
                );
            }
            if let Some(desc_text) = description {
                card = card.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_3)
                        .child(desc_text.clone()),
                );
            }
            for c in children {
                card = card.child(render_ui_node(plugin_id, view_id, c, t));
            }
            card.into_any_element()
        }
        UiNode::Tabs { active, items, .. } => {
            let active_id = active
                .as_deref()
                .or_else(|| items.first().map(|it| it.id.as_str()));
            let mut header = div().flex().items_center().gap(px(4.0));
            let mut body: Option<AnyElement> = None;
            for item in items {
                let is_active = Some(item.id.as_str()) == active_id;
                header = header.child(
                    div()
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(RADIUS_XS))
                        .bg(if is_active { t.accent_bg } else { t.fill })
                        .text_size(px(t.fs_xs))
                        .text_color(if is_active { t.fg } else { t.fg_3 })
                        .child(item.label.clone()),
                );
                if is_active {
                    body = Some(render_ui_node(plugin_id, view_id, &item.child, t));
                }
            }
            let mut col = div()
                .id(elem_id)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(header);
            if let Some(b) = body {
                col = col.child(b);
            }
            col.into_any_element()
        }
        UiNode::Collapsible {
            title, open, child, ..
        } => {
            let mut box_el = div()
                .id(elem_id)
                .w_full()
                .p(px(8.0))
                .rounded(px(RADIUS_SM))
                .bg(t.bg_2)
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(t.fg_2)
                        .child(title.clone()),
                );
            if *open {
                box_el = box_el.child(render_ui_node(plugin_id, view_id, child, t));
            }
            box_el.into_any_element()
        }
        UiNode::Spacer { .. } => div().id(elem_id).flex_1().into_any_element(),
        UiNode::Divider { .. } => div()
            .id(elem_id)
            .w_full()
            .h(px(1.0))
            .bg(t.line)
            .into_any_element(),
        UiNode::Heading { text, level, .. } => {
            let fs = match level {
                1 => t.fs_base + 5.0,
                2 => t.fs_base + 2.0,
                _ => t.fs_md,
            };
            div()
                .id(elem_id)
                .text_size(px(fs))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.fg)
                .child(text.clone())
                .into_any_element()
        }
        UiNode::Text {
            text, tone, mono, ..
        } => {
            let mut el = div()
                .id(elem_id)
                .text_size(px(if *mono { t.fs_xs } else { t.fs_sm }))
                .text_color(tone_color(*tone, t));
            if *mono {
                el = el.font_family("monospace");
            }
            el.child(text.clone()).into_any_element()
        }
        UiNode::Markdown { content, .. } => div()
            .id(elem_id)
            .w_full()
            .child(TextView::markdown(
                ElementId::Name(format!("ext-md:{plugin_id}:{view_id}:{}", node.node_id()).into()),
                content.clone(),
            ))
            .into_any_element(),
        UiNode::Code { lang, content, .. } => div()
            .id(elem_id)
            .w_full()
            .p(px(10.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(if lang.is_empty() {
                        "text".to_string()
                    } else {
                        lang.clone()
                    }),
            )
            .child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(content.clone()))
            .into_any_element(),
        UiNode::Diff { unified, .. } => div()
            .id(elem_id)
            .w_full()
            .p(px(10.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .text_size(px(t.fs_xs))
            .text_color(t.fg_2)
            .child(unified.clone())
            .into_any_element(),
        UiNode::Svg { content, .. } => div()
            .id(elem_id)
            .p(px(8.0))
            .rounded(px(RADIUS_SM))
            .bg(t.bg_2)
            .border_1()
            .border_color(t.line)
            .text_size(px(t.fs_xs))
            .text_color(t.fg_3)
            .child(format!("SVG ({} bytes)", content.len()))
            .into_any_element(),
        UiNode::Badge { label, tone, .. } => div()
            .id(elem_id)
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(RADIUS_XS))
            .bg(tone_bg(*tone, t))
            .text_size(px(t.fs_xs))
            .text_color(tone_color(*tone, t))
            .child(label.clone())
            .into_any_element(),
        UiNode::Alert {
            title,
            message,
            tone,
            ..
        } => {
            let mut el = div()
                .id(elem_id)
                .w_full()
                .p(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(tone_bg(*tone, t))
                .border_1()
                .border_color(t.line)
                .flex()
                .flex_col()
                .gap(px(4.0));
            if let Some(t_str) = title {
                el = el.child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(tone_color(*tone, t))
                        .child(t_str.clone()),
                );
            }
            el.child(div().text_size(px(t.fs_xs)).text_color(t.fg_2).child(message.clone()))
                .into_any_element()
        }
        UiNode::Spinner { label, .. } => div()
            .id(elem_id)
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(t.fs_xs))
            .text_color(t.fg_3)
            .child(Icon::new(IconName::Loader).size(px(12.0)).text_color(t.accent))
            .child(label.clone().unwrap_or_default())
            .into_any_element(),
        UiNode::Empty {
            title, description, ..
        } => div()
            .id(elem_id)
            .w_full()
            .p(px(20.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(t.fg_2)
                    .child(title.clone()),
            )
            .child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_4)
                    .child(description.clone().unwrap_or_default()),
            )
            .into_any_element(),
        UiNode::Progress { value, label, .. } => {
            render_progress_node(elem_id, *value, label.as_deref(), t)
        }
        UiNode::KeyValueList { items, .. } => render_kv_list(elem_id, items, t),
        UiNode::Table { columns, rows, .. } => render_table_node(elem_id, columns, rows, t),
        UiNode::Chart {
            kind,
            title,
            series,
            ..
        } => render_chart_node(elem_id, *kind, title.as_deref(), series, t),
        UiNode::Button {
            label,
            primary,
            danger,
            disabled,
            on_click,
            ..
        } => render_button_node(
            elem_id, plugin_id, view_id, label, *primary, *danger, *disabled, on_click, t,
        ),
        UiNode::Toggle {
            label,
            checked,
            action_id,
            ..
        }
        | UiNode::Checkbox {
            label,
            checked,
            action_id,
            ..
        } => render_toggle_node(elem_id, plugin_id, view_id, label, *checked, action_id, t),
        UiNode::Input {
            label,
            placeholder,
            value,
            ..
        } => render_input_preview(elem_id, label.as_deref(), placeholder.as_deref(), value, t),
        UiNode::Select {
            label,
            value,
            options,
            action_id,
            ..
        } => render_select_node(
            elem_id,
            plugin_id,
            view_id,
            label.as_deref(),
            value.as_deref(),
            options,
            action_id,
            t,
        ),
    }
}

/// 分发插件视图内触发的受控 `UiAction`。
pub fn execute_ui_action(plugin_id: &str, view_id: &str, action: UiAction, cx: &mut App) {
    match action {
        UiAction::Emit { action_id, payload } => {
            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                let pid = plugin_id.to_string();
                let vid = view_id.to_string();
                cx.spawn(async move |_| {
                    let _ = host
                        .spawn_agent(|agent| async move {
                            services::desktop_plugins::send_desktop_view_action(
                                &agent, &pid, &vid, &action_id, payload,
                            )
                            .await
                        })
                        .await;
                })
                .detach();
            }
        }
        UiAction::RunCommand { command, args } => {
            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                let pid = plugin_id.to_string();
                cx.spawn(async move |_| {
                    let _ = host
                        .spawn_agent(|agent| async move {
                            services::desktop_plugins::invoke_desktop_command(
                                &agent, &pid, &command, args,
                            )
                            .await
                        })
                        .await;
                })
                .detach();
            }
        }
        UiAction::OpenView { view_id } => {
            NavController::open_plugin_view(plugin_id.to_string(), view_id, cx);
        }
        UiAction::OpenFile { path, .. } => {
            NavController::open_workspace_file(path, cx);
        }
        UiAction::OpenUrl { url } => {
            let _ = crate::os::open_safe_external_url(&url, cx);
        }
        UiAction::PrefillComposer { text } => {
            NavController::open_chat_with_prefill(text, cx);
        }
        UiAction::CopyText { text } => {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        UiAction::Toast { tone, message } => {
            let kind = match tone {
                UiTone::Success => ToastKind::Success,
                UiTone::Warning => ToastKind::Warn,
                UiTone::Danger => ToastKind::Error,
                _ => ToastKind::Info,
            };
            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                h.0.update(cx, |store, cx| store.push_toast(kind, message, cx));
            }
        }
    }
}
