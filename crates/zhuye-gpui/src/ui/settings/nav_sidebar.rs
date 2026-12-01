//! 设置页左侧分组目录定义、实时搜索过滤与导航栏渲染。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    Context, Entity, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::ZhuyeTheme;
use crate::ui::nav::NavController;
use crate::ui::primitives::{pill_btn, tr};
use crate::ui::settings::view::SettingsView;

#[derive(Clone, Copy)]
struct SecDef {
    id: &'static str,
    label_key: &'static str,
    group_key: &'static str,
}

const GROUPS_ORDER: &[&str] = &[
    "settingsPage.group.basics",
    "settingsPage.group.agent",
    "settingsPage.group.data",
];

const SECTIONS: &[SecDef] = &[
    SecDef {
        id: "general",
        label_key: "settingsPage.nav.general",
        group_key: "settingsPage.group.basics",
    },
    SecDef {
        id: "appearance",
        label_key: "settingsPage.nav.appearance",
        group_key: "settingsPage.group.basics",
    },
    SecDef {
        id: "groups",
        label_key: "settingsPage.nav.models",
        group_key: "settingsPage.group.basics",
    },
    SecDef {
        id: "remote",
        label_key: "settingsPage.nav.remote",
        group_key: "settingsPage.group.basics",
    },
    SecDef {
        id: "personalization",
        label_key: "settingsPage.nav.personalization",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "behavior",
        label_key: "settingsPage.nav.behavior",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "memory",
        label_key: "settingsPage.nav.memory",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "agents",
        label_key: "settingsPage.nav.subagents",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "plugins",
        label_key: "settingsPage.nav.plugins",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "mcp",
        label_key: "settingsPage.nav.mcp",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "skills",
        label_key: "settingsPage.nav.skills",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "hooks",
        label_key: "settingsPage.nav.hooks",
        group_key: "settingsPage.group.agent",
    },
    SecDef {
        id: "usage",
        label_key: "settingsPage.nav.usage",
        group_key: "settingsPage.group.data",
    },
    SecDef {
        id: "advanced",
        label_key: "settingsPage.nav.advanced",
        group_key: "settingsPage.group.data",
    },
];

/// 渲染设置页左侧分组导航栏（返回按钮 + 实时搜索框 + 分组列表）。
pub(crate) fn render_settings_nav(
    active_section: &str,
    search_input: &Entity<InputState>,
    t: &ZhuyeTheme,
    cx: &mut Context<SettingsView>,
) -> gpui_kit::Div {
    let q = search_input.read(cx).value().to_lowercase();

    div()
        .w(px(250.0))
        .h_full()
        .border_r_1()
        .border_color(t.line)
        .bg(t.bg_2)
        .p(px(12.0))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            pill_btn("set-back-btn", tr("settingsPage.back", cx), false, t)
                .on_click(|_, _, cx| NavController::go_chat(cx)),
        )
        .child(Input::new(search_input).cleanable(true))
        .child(
            div()
                .id("set-nav-scroll")
                .flex_1()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .children(GROUPS_ORDER.iter().map(|gkey| {
                    let items: Vec<_> = SECTIONS
                        .iter()
                        .filter(|s| s.group_key == *gkey)
                        .filter(|s| {
                            q.is_empty()
                                || tr(s.label_key, cx).to_lowercase().contains(&q)
                                || s.id.contains(&q)
                        })
                        .copied()
                        .collect();
                    div().when(!items.is_empty(), |grp| {
                        grp.flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .text_size(px(11.0))
                                    .text_color(t.fg_4)
                                    .child(tr(gkey, cx)),
                            )
                            .children(items.into_iter().map(|s| {
                                let active = active_section == s.id;
                                let id = s.id.to_string();
                                pill_btn(
                                    format!("set-nav-{}", s.id),
                                    tr(s.label_key, cx),
                                    active,
                                    t,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.active_section = id.clone();
                                        cx.notify();
                                    },
                                ))
                            }))
                    })
                })),
        )
}
