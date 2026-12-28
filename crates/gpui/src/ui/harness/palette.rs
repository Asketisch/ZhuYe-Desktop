//! ⌘K 全局命令面板模态窗视图与模糊过滤渲染。

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _, Styled, Window, div,
    px,
};

use crate::i18n::{I18nState, Locale, t as t_static};
use crate::stores::ShellUiHandle;
use crate::theme::tokens::{RADIUS_LG, RADIUS_SM};
use crate::ui::fuzzy::{best_fuzzy_score, fuzzy_rank};
use crate::ui::harness::palette_catalog::{
    PaletteAction, execute_palette_action, visible_palette_catalog,
};
use crate::ui::nav::ShellActions;
use crate::ui::primitives::{badge_pill, key_hint, theme, tr};

/// 命令面板统一候选动作（内置动作 + 社区插件动态命令/主题切换）。
#[derive(Clone)]
enum PaletteEntryAction {
    Builtin(PaletteAction),
    PluginCommand {
        plugin_id: String,
        command_id: String,
    },
    PluginTheme {
        full_id: String,
    },
    ResetBuiltinTheme,
    PluginUiHint {
        command: Option<String>,
    },
}

#[derive(Clone)]
struct ResolvedPaletteRow {
    id: String,
    label: String,
    category: String,
    icon: IconName,
    keywords: Vec<String>,
    action: PaletteEntryAction,
}

fn execute_entry(action: PaletteEntryAction, window: &mut Window, cx: &mut App) {
    match action {
        PaletteEntryAction::Builtin(a) => execute_palette_action(a, window, cx),
        PaletteEntryAction::PluginCommand {
            plugin_id,
            command_id,
        } => {
            ShellActions::toggle_palette(Some(false), cx);
            if let Some(host) = cx.try_global::<crate::app::HostRuntime>().cloned() {
                cx.spawn(async move |_| {
                    let _ = host
                        .spawn_agent(|agent| async move {
                            zhuye_desktop_host::services::desktop_plugins::invoke_desktop_command(
                                &agent,
                                &plugin_id,
                                &command_id,
                                serde_json::json!({}),
                            )
                            .await
                        })
                        .await;
                })
                .detach();
            }
        }
        PaletteEntryAction::PluginTheme { full_id } => {
            ShellActions::toggle_palette(Some(false), cx);
            crate::theme::ThemeState::set_active_theme_id(Some(full_id.clone()), cx);
            if let Some(prefs) = cx.try_global::<crate::stores::PreferencesStore>() {
                prefs.update(|d| d.active_theme_id = Some(full_id));
            }
        }
        PaletteEntryAction::ResetBuiltinTheme => {
            ShellActions::toggle_palette(Some(false), cx);
            crate::theme::ThemeState::set_active_theme_id(None, cx);
            if let Some(prefs) = cx.try_global::<crate::stores::PreferencesStore>() {
                prefs.update(|d| d.active_theme_id = None);
            }
        }
        PaletteEntryAction::PluginUiHint { command } => {
            ShellActions::toggle_palette(Some(false), cx);
            if let Some(cmd) = command {
                crate::ui::nav::NavController::open_chat_with_prefill(format!("{cmd} "), cx);
            } else {
                crate::ui::nav::NavController::navigate(crate::ui::nav::NavRoute::Marketplace, cx);
            }
        }
    }
}

// 保持 `harness::palette::InboxOverlay` 对外部调用方的重导出兼容。
pub use crate::ui::harness::inbox_overlay::InboxOverlay;

type PaletteCacheKey = (String, Locale, u64, bool);

/// ⌘K 全局模糊搜索命令面板视图。
pub struct CommandPaletteView {
    input: Entity<InputState>,
    scroll_handle: ScrollHandle,
    active_idx: usize,
    was_open: bool,
    cache: Option<(PaletteCacheKey, Vec<ResolvedPaletteRow>)>,
}

impl CommandPaletteView {
    /// 构造全局命令面板并监听搜索输入变化。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph = tr("palette.placeholder", cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _window, cx| {
            if matches!(ev, InputEvent::Change) {
                this.active_idx = 0;
                this.scroll_handle.scroll_to_item(0);
                cx.notify();
            }
        })
        .detach();
        // 语言切换时更新命令面板输入框占位提示
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("palette.placeholder", cx);
            this.input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            this.cache = None;
            cx.notify();
        })
        .detach();
        Self {
            input,
            scroll_handle: ScrollHandle::new(),
            active_idx: 0,
            was_open: false,
            cache: None,
        }
    }

    fn filtered(&mut self, cx: &App) -> Vec<ResolvedPaletteRow> {
        let query = self.input.read(cx).value().to_string();
        let locale = I18nState::current_locale(cx);
        let plugin_rev = crate::stores::PluginUiStore::handle(cx).map_or(0, |h| h.read(cx).rev);
        let has_custom_theme = crate::theme::ThemeState::active_theme_id(cx).is_some();
        let key = (query.clone(), locale, plugin_rev, has_custom_theme);
        if let Some((cached_key, cached_rows)) = &self.cache
            && *cached_key == key
        {
            return cached_rows.clone();
        }
        let mut rows: Vec<ResolvedPaletteRow> = visible_palette_catalog(cx)
            .into_iter()
            .map(|item| {
                let mut kw: Vec<String> = item.keywords.iter().map(|s| (*s).to_string()).collect();
                kw.push(t_static(item.label_key, Locale::En));
                ResolvedPaletteRow {
                    id: item.id.to_string(),
                    label: tr(item.label_key, cx),
                    category: tr(item.category, cx),
                    icon: item.icon,
                    keywords: kw,
                    action: PaletteEntryAction::Builtin(item.action),
                }
            })
            .collect();
        // 若当前已激活社区主题，提供一键回退内置暖石墨主题入口。
        if crate::theme::ThemeState::active_theme_id(cx).is_some() {
            rows.push(ResolvedPaletteRow {
                id: "builtin-theme-reset".into(),
                label: tr("palette.item.resetTheme", cx),
                category: tr("palette.cat.theme", cx),
                icon: IconName::Palette,
                keywords: vec![
                    "theme".into(),
                    "reset".into(),
                    "default".into(),
                    "graphite".into(),
                ],
                action: PaletteEntryAction::ResetBuiltinTheme,
            });
        }
        // 动态追加已加载桌面插件声明的命令与社区主题。
        if let Some(handle) = crate::stores::PluginUiStore::handle(cx) {
            let store = handle.read(cx);
            for (pid, cmd) in store.all_commands() {
                let mut kw = cmd.keywords;
                kw.push(pid.clone());
                kw.push(cmd.id.clone());
                rows.push(ResolvedPaletteRow {
                    id: format!("ext-cmd:{pid}:{}", cmd.id),
                    label: cmd.title,
                    category: cmd.category.unwrap_or_else(|| pid.clone()),
                    icon: crate::ui::plugins::icon_from_name(cmd.icon.as_deref()),
                    keywords: kw,
                    action: PaletteEntryAction::PluginCommand {
                        plugin_id: pid,
                        command_id: cmd.id,
                    },
                });
            }
            for th in &store.themes {
                rows.push(ResolvedPaletteRow {
                    id: format!("ext-theme:{}", th.full_id),
                    label: format!("Theme: {}", th.label),
                    category: th.plugin_id.clone(),
                    icon: IconName::Palette,
                    keywords: vec!["theme".into(), th.label.clone(), th.theme_id.clone()],
                    action: PaletteEntryAction::PluginTheme {
                        full_id: th.full_id.clone(),
                    },
                });
            }
            for h in store.ui_hints_for_slot("command_palette") {
                let mut kw = vec![h.plugin.clone(), h.id.clone()];
                if let Some(ref c) = h.command {
                    kw.push(c.clone());
                }
                if let Some(ref d) = h.description {
                    kw.push(d.clone());
                }
                rows.push(ResolvedPaletteRow {
                    id: format!("uh-pal:{}:{}", h.plugin, h.id),
                    label: h.label,
                    category: h.plugin,
                    icon: IconName::Star,
                    keywords: kw,
                    action: PaletteEntryAction::PluginUiHint { command: h.command },
                });
            }
        }
        let ranked = fuzzy_rank(&query, rows, 32, |q, row| {
            best_fuzzy_score(
                q,
                std::iter::once(row.label.as_str()).chain(row.keywords.iter().map(String::as_str)),
            )
        });
        self.cache = Some((key, ranked.clone()));
        ranked
    }
}

impl Render for CommandPaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = cx
            .try_global::<ShellUiHandle>()
            .is_some_and(|h| h.0.read(cx).palette_open);
        if open && !self.was_open {
            self.was_open = true;
            self.active_idx = 0;
            self.input.update(cx, |st, cx| {
                st.set_value("", window, cx);
                st.focus(window, cx);
            });
        } else if !open {
            self.was_open = false;
            return div().into_any_element();
        }

        let t = theme(cx);
        let hits = self.filtered(cx);
        if self.active_idx >= hits.len() && !hits.is_empty() {
            self.active_idx = hits.len() - 1;
        }
        let hits_enter = hits.clone();
        let fill = t.fill;

        div()
            .id("zhuye-command-palette-scrim")
            .absolute()
            .inset_0()
            .bg(t.bg.opacity(0.65))
            .flex()
            .justify_center()
            .pt(px(88.0))
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                ShellActions::toggle_palette(Some(false), cx);
            })
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "escape" => ShellActions::toggle_palette(Some(false), cx),
                    "up" => {
                        this.active_idx = this.active_idx.saturating_sub(1);
                        this.scroll_handle.scroll_to_item(this.active_idx);
                        cx.notify();
                    }
                    "down" => {
                        if this.active_idx + 1 < hits_enter.len() {
                            this.active_idx += 1;
                            this.scroll_handle.scroll_to_item(this.active_idx);
                            cx.notify();
                        }
                    }
                    "enter" => {
                        if let Some(row) = hits_enter.get(this.active_idx) {
                            execute_entry(row.action.clone(), window, cx);
                        }
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .id("zhuye-command-palette-card")
                    .w(px(540.0))
                    .max_h(px(420.0))
                    .flex()
                    .flex_col()
                    .rounded(px(RADIUS_LG))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.line_2)
                    .overflow_hidden()
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(14.0))
                            .py(px(10.0))
                            .border_b_1()
                            .border_color(t.line)
                            .child(
                                Icon::new(IconName::Search)
                                    .size(px(15.0))
                                    .text_color(t.fg_3),
                            )
                            .child(div().flex_1().child(Input::new(&self.input)))
                            .child(key_hint("Esc", &t)),
                    )
                    .child(
                        div()
                            .id("palette-results")
                            .flex_1()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll_handle)
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(hits.into_iter().enumerate().map(|(idx, row)| {
                                let selected = idx == self.active_idx;
                                let action = row.action.clone();
                                div()
                                    .id(gpui_kit::SharedString::from(format!(
                                        "pal-item-{}",
                                        row.id
                                    )))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(if selected {
                                        t.accent_soft
                                    } else {
                                        t.bg.opacity(0.0)
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(fill))
                                    .on_click(move |_, window, cx| {
                                        execute_entry(action.clone(), window, cx);
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(Icon::new(row.icon).size(px(14.0)).text_color(
                                                if selected { t.accent } else { t.fg_3 },
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(t.fs_sm))
                                                    .text_color(t.fg)
                                                    .child(row.label),
                                            ),
                                    )
                                    .child(badge_pill(row.category, t.fill, t.fg_3, &t))
                            })),
                    ),
            )
            .into_any_element()
    }
}
