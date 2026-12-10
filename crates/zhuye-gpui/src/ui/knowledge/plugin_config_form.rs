//! 插件 `user_config` 动态配置表单（支持布尔开关、文本/数值输入与文件/目录原生选择器）。

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::plugins::PluginUserConfigField;

use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::knowledge::plugins_tab::PluginsTabHandlers;
use crate::ui::primitives::{pill_btn, tr};

/// 文件/目录选择回调：`(plugin_id, field_key, is_directory)`。
pub(crate) type PickConfigPathCb = Rc<dyn Fn(String, String, bool, &mut Window, &mut App)>;

/// 渲染单个插件的 `user_config` 动态表单。
pub(crate) fn render_user_config_panel(
    plugin_id: &str,
    fields: &[PluginUserConfigField],
    bool_drafts: &HashMap<(String, String), bool>,
    cfg_inputs: &HashMap<(String, String), Entity<InputState>>,
    t: &ZhuyeTheme,
    cx: &App,
    h: &PluginsTabHandlers,
) -> AnyElement {
    let pid_save = plugin_id.to_string();
    let fields_save = fields.to_vec();
    let on_save = h.on_save_cfg.clone();

    div()
        .pt(px(8.0))
        .border_t_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .children(fields.iter().enumerate().map(|(fi, f)| {
            let pid_f = plugin_id.to_string();
            let key_f = f.key.clone();
            let ctl: AnyElement = if f.field_type == "boolean" {
                let checked = bool_drafts
                    .get(&(plugin_id.to_string(), f.key.clone()))
                    .copied()
                    .or_else(|| f.value.as_bool())
                    .unwrap_or(false);
                let cb = h.on_toggle_bool_field.clone();
                pill_btn(
                    format!("pl-cfgtog-{plugin_id}-{fi}"),
                    if checked {
                        tr("common.on", cx)
                    } else {
                        tr("common.off", cx)
                    },
                    checked,
                    t,
                )
                .on_click(move |_, w, cx| cb(pid_f.clone(), key_f.clone(), !checked, w, cx))
                .into_any_element()
            } else if let Some(ent) = cfg_inputs.get(&(plugin_id.to_string(), f.key.clone())) {
                let is_path = f.field_type == "file" || f.field_type == "directory";
                let is_dir = f.field_type == "directory";
                let cb_pick = h.on_pick_config_path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().w(px(220.0)).child(Input::new(ent)))
                    .when(is_path, |row| {
                        row.child(
                            pill_btn(
                                format!("pl-cfgpick-{plugin_id}-{fi}"),
                                tr("common.browse", cx),
                                false,
                                t,
                            )
                            .on_click(move |_, w, cx| {
                                cb_pick(pid_f.clone(), key_f.clone(), is_dir, w, cx)
                            }),
                        )
                    })
                    .into_any_element()
            } else {
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface_2)
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_2)
                    .child(f.value.to_string())
                    .into_any_element()
            };

            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.fg)
                                .child(f.title.clone()),
                        )
                        .when_some(f.description.as_ref(), |col, desc| {
                            col.child(
                                div()
                                    .text_size(px(t.fs_xs))
                                    .text_color(t.fg_4)
                                    .child(desc.clone()),
                            )
                        }),
                )
                .child(ctl)
        }))
        .child(
            div().flex().justify_end().child(
                pill_btn(
                    format!("pl-cfgsave-{plugin_id}"),
                    tr("marketplace.saveConfig", cx),
                    true,
                    t,
                )
                .on_click(move |_, w, cx| on_save(pid_save.clone(), fields_save.clone(), w, cx)),
            ),
        )
        .into_any_element()
}
