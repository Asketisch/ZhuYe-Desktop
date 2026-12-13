//! 设置页左侧分组目录定义、实时搜索过滤与导航栏渲染。

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    Context, Entity, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled, div, prelude::FluentBuilder as _, px,
};

use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::nav::NavController;
use crate::ui::primitives::{named_debug_selector, pill_btn, tr};
use crate::ui::settings::view::SettingsView;

#[derive(Clone)]
struct SecDef {
    id: &'static str,
    label_key: &'static str,
    group_key: &'static str,
    icon: IconName,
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
        icon: IconName::Settings,
    },
    SecDef {
        id: "appearance",
        label_key: "settingsPage.nav.appearance",
        group_key: "settingsPage.group.basics",
        icon: IconName::Palette,
    },
    SecDef {
        id: "groups",
        label_key: "settingsPage.nav.models",
        group_key: "settingsPage.group.basics",
        icon: IconName::Cpu,
    },
    SecDef {
        id: "personalization",
        label_key: "settingsPage.nav.personalization",
        group_key: "settingsPage.group.agent",
        icon: IconName::User,
    },
    SecDef {
        id: "prompts",
        label_key: "settingsPage.nav.prompts",
        group_key: "settingsPage.group.agent",
        icon: IconName::FileText,
    },
    SecDef {
        id: "behavior",
        label_key: "settingsPage.nav.behavior",
        group_key: "settingsPage.group.agent",
        icon: IconName::Settings2,
    },
    SecDef {
        id: "memory",
        label_key: "settingsPage.nav.memory",
        group_key: "settingsPage.group.agent",
        icon: IconName::BookOpen,
    },
    SecDef {
        id: "kms",
        label_key: "settingsPage.nav.kms",
        group_key: "settingsPage.group.agent",
        icon: IconName::FileText,
    },
    SecDef {
        id: "agents",
        label_key: "settingsPage.nav.agents",
        group_key: "settingsPage.group.agent",
        icon: IconName::Bot,
    },
    SecDef {
        id: "automation",
        label_key: "settingsPage.nav.automation",
        group_key: "settingsPage.group.agent",
        icon: IconName::Play,
    },
    SecDef {
        id: "plugins",
        label_key: "settingsPage.nav.plugins",
        group_key: "settingsPage.group.agent",
        icon: IconName::Star,
    },
    SecDef {
        id: "mcp",
        label_key: "settingsPage.nav.mcp",
        group_key: "settingsPage.group.agent",
        icon: IconName::Network,
    },
    SecDef {
        id: "skills",
        label_key: "settingsPage.nav.skills",
        group_key: "settingsPage.group.agent",
        icon: IconName::Frame,
    },
    SecDef {
        id: "hooks",
        label_key: "settingsPage.nav.hooks",
        group_key: "settingsPage.group.agent",
        icon: IconName::Globe,
    },
    SecDef {
        id: "sandbox",
        label_key: "nav.sandbox",
        group_key: "settingsPage.group.agent",
        icon: IconName::CircleCheck,
    },
    SecDef {
        id: "remote",
        label_key: "nav.remote",
        group_key: "settingsPage.group.agent",
        icon: IconName::Globe,
    },
    SecDef {
        id: "usage",
        label_key: "settingsPage.nav.usage",
        group_key: "settingsPage.group.data",
        icon: IconName::ChartPie,
    },
    SecDef {
        id: "trace",
        label_key: "traces.title",
        group_key: "settingsPage.group.data",
        icon: IconName::Cpu,
    },
    SecDef {
        id: "advanced",
        label_key: "settingsPage.nav.advanced",
        group_key: "settingsPage.group.data",
        icon: IconName::Menu,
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
                        .cloned()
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
                                let row_id =
                                    gpui_kit::SharedString::from(format!("set-nav-{}", s.id));
                                let elem_id: gpui_kit::ElementId = row_id.into();
                                let fill = t.fill;
                                named_debug_selector(
                                    div()
                                        .id(elem_id.clone())
                                        .w_full()
                                        .h(px(32.0))
                                        .px(px(10.0))
                                        .rounded(px(RADIUS_SM))
                                        .cursor_pointer()
                                        .bg(if active { t.accent_bg } else { t.bg_2 })
                                        .border_1()
                                        .border_color(if active { t.accent_line } else { t.bg_2 })
                                        .hover(move |st| if active { st } else { st.bg(fill) })
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            Icon::new(s.icon.clone())
                                                .size(px(14.0))
                                                .text_color(if active { t.accent } else { t.fg_3 }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .overflow_hidden()
                                                .text_size(px(t.fs_sm))
                                                .font_weight(if active {
                                                    gpui_kit::FontWeight::MEDIUM
                                                } else {
                                                    gpui_kit::FontWeight::NORMAL
                                                })
                                                .text_color(if active { t.fg } else { t.fg_2 })
                                                .child(tr(s.label_key, cx)),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.active_section = id.clone();
                                            cx.notify();
                                        })),
                                    &elem_id,
                                )
                            }))
                    })
                })),
        )
}
