//! `/` 斜杠命令补全过滤与浮层渲染（合并内置命令、已挂载插件命令及用户 commands 目录命令）。

use gpui_kit::component::input::{Escape, IndentInline, MoveDown, MoveUp};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use zhuye_desktop_host::services::plugins::PluginCommandInfo;

use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::input::composer::ComposerView;
use crate::ui::input::composer_submit::set_textarea_value_at_end;
use crate::ui::input::slash::SLASH_COMMANDS;
use crate::ui::primitives::{badge_pill, fuzzy_score, tr};

/// 为 `ComposerView` 渲染斜杠补全浮层并在点击时填回输入框（保持 `composer.rs` ≤ 500 行）。
pub(crate) fn composer_slash_popup(
    view: &ComposerView,
    t: &ZhuyeTheme,
    cx: &mut Context<ComposerView>,
) -> AnyElement {
    let Some(q) = &view.slash_query else {
        return div().into_any_element();
    };
    let weak = cx.entity().downgrade();
    let plugin_cmds = &view.pickers.read(cx).plugin_cmds;
    render_slash_popup(
        q,
        plugin_cmds,
        view.slash_idx,
        t,
        cx,
        move |name, window, cx| {
            let _ = weak.update(cx, |this, cx| {
                apply_slash_completion(this, &name, window, cx);
            });
        },
    )
}

fn apply_slash_completion(
    view: &mut ComposerView,
    name: &str,
    window: &mut Window,
    cx: &mut Context<ComposerView>,
) {
    view.slash_query = None;
    view.slash_idx = 0;
    let fill = format!("/{name} ");
    view.persist_draft(&fill, cx);
    view.textarea.update(cx, |st, cx| {
        set_textarea_value_at_end(st, fill, window, cx);
    });
    cx.notify();
}

fn current_slash_suggestions(view: &ComposerView, cx: &App) -> Vec<SlashSuggestion> {
    let Some(q) = view.slash_query.as_deref() else {
        return Vec::new();
    };
    let plugin_cmds = &view.pickers.read(cx).plugin_cmds;
    filter_slash_suggestions(q, plugin_cmds)
}

/// 为输入包裹容器挂载斜杠浮层键盘拦截（`Tab` 补全高亮项、`↑/↓` 切换、`Esc` 关闭）。
pub(crate) fn attach_slash_key_handlers(
    el: Stateful<gpui_kit::Div>,
    cx: &mut Context<ComposerView>,
) -> Stateful<gpui_kit::Div> {
    el.capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
        let cmds = current_slash_suggestions(this, cx);
        if cmds.is_empty() {
            return;
        }
        let idx = this.slash_idx.min(cmds.len() - 1);
        apply_slash_completion(this, &cmds[idx].name, window, cx);
        cx.stop_propagation();
    }))
    .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
        let cmds = current_slash_suggestions(this, cx);
        if cmds.is_empty() {
            return;
        }
        let idx = this.slash_idx.min(cmds.len() - 1);
        this.slash_idx = (idx + 1) % cmds.len();
        cx.notify();
        cx.stop_propagation();
    }))
    .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
        let cmds = current_slash_suggestions(this, cx);
        if cmds.is_empty() {
            return;
        }
        let idx = this.slash_idx.min(cmds.len() - 1);
        this.slash_idx = if idx == 0 { cmds.len() - 1 } else { idx - 1 };
        cx.notify();
        cx.stop_propagation();
    }))
    .capture_action(cx.listener(|this, _: &Escape, _, cx| {
        if this.slash_query.is_some() {
            this.slash_query = None;
            this.slash_idx = 0;
            cx.notify();
            cx.stop_propagation();
        }
    }))
}

/// 单条斜杠命令补全候选（静态内置或动态插件/用户命令）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashSuggestion {
    pub name: String,
    pub description: String,
    pub category: &'static str,
}

/// 按输入前缀过滤斜杠命令：静态内置命令 + 已挂载插件与用户 `~/.zhuye/commands` 命令。
pub fn filter_slash_suggestions(
    query: &str,
    plugin_cmds: &[PluginCommandInfo],
) -> Vec<SlashSuggestion> {
    let q = query.trim().trim_start_matches('/');
    let mut hits: Vec<(i32, SlashSuggestion)> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for cmd in SLASH_COMMANDS.iter().filter(|c| !c.hidden) {
        let mut best = fuzzy_score(q, cmd.name);
        for alias in cmd.aliases {
            if let Some(s) = fuzzy_score(q, alias) {
                best = Some(best.map_or(s, |b| b.max(s)));
            }
        }
        if let Some(score) = best
            && seen.insert(cmd.name.to_string())
        {
            hits.push((
                score,
                SlashSuggestion {
                    name: cmd.name.to_string(),
                    description: cmd.summary_key.to_string(),
                    category: cmd.category,
                },
            ));
        }
    }

    for p in plugin_cmds {
        if !seen.insert(p.name.clone()) {
            continue;
        }
        if let Some(score) = fuzzy_score(q, &p.name) {
            let category = if p.name.contains(':') {
                "slash.pluginCmd"
            } else {
                "slash.userCmd"
            };
            hits.push((
                score,
                SlashSuggestion {
                    name: p.name.clone(),
                    description: p.description.clone().unwrap_or_default(),
                    category,
                },
            ));
        }
    }

    if !q.is_empty() {
        hits.sort_by_key(|a| std::cmp::Reverse(a.0));
    }
    hits.truncate(16);
    hits.into_iter().map(|(_, s)| s).collect()
}

/// `/` 斜杠命令补全浮层（含插件与用户自定义斜杠命令）。
pub(crate) fn render_slash_popup<F>(
    query: &str,
    plugin_cmds: &[PluginCommandInfo],
    active_idx: usize,
    t: &ZhuyeTheme,
    cx: &App,
    on_pick: F,
) -> AnyElement
where
    F: Fn(String, &mut Window, &mut App) + Clone + 'static,
{
    let cmds = filter_slash_suggestions(query, plugin_cmds);
    if cmds.is_empty() {
        return div().into_any_element();
    }
    let fill = t.fill;
    div()
        .id("composer-slash-popup")
        .debug_selector(|| "composer-slash-popup".into())
        .max_h(px(230.0))
        .overflow_y_scrollbar()
        .id("composer-slash-popup-scroll")
        .p(px(4.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line_2)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(cmds.into_iter().enumerate().map(|(idx, cmd)| {
            let selected = idx == active_idx;
            let cb = on_pick.clone();
            let name = cmd.name.clone();
            let desc = if cmd.category == "slash.pluginCmd" || cmd.category == "slash.userCmd" {
                cmd.description
            } else {
                tr(&cmd.description, cx)
            };
            let cat_label = if cmd.category.starts_with("slash.") {
                tr(cmd.category, cx)
            } else {
                cmd.category.to_string()
            };
            div()
                .id(gpui_kit::SharedString::from(format!(
                    "slash-opt-{}",
                    cmd.name
                )))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(RADIUS_XS))
                .bg(if selected {
                    t.accent_soft
                } else {
                    t.bg.opacity(0.0)
                })
                .cursor_pointer()
                .hover(move |s| s.bg(fill))
                .on_click(move |_, window, cx| cb(name.clone(), window, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(t.fs_sm))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(t.accent)
                                .child(format!("/{}", cmd.name)),
                        )
                        .child(div().text_size(px(t.fs_xs)).text_color(t.fg_3).child(desc)),
                )
                .child(badge_pill(&cat_label, t.fill, t.fg_4, t))
        }))
        .into_any_element()
}
