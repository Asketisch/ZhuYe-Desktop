//! 桌面端 WASM 插件前端状态单源（`PluginUiStore`）。
//!
//! 汇总活跃插件的声明贡献索引（视图/命令/菜单/提及源/渲染器/快捷键/深链）、
//! 各动态视图的 `UiNode` 渲染树、状态栏芯片、角标汇总、待审批权限弹窗队列与 DevTools 日志。

use std::collections::{BTreeMap, VecDeque};

#[cfg(test)]
mod tests;

use gpui_kit::{App, AppContext as _, Context, Entity, Global};
use zhuye_desktop_host::services::plugins::PluginUiHintInfo;
use zhuye_plugin_api::{
    CommandContribution, ComposerActionSpec, ConsentRequest, DesktopPluginSnapshot, DesktopUiEvent,
    HotkeyContribution, KeybindingContribution, LoadedLocalePack, LoadedThemePack,
    MentionProviderSpec, MenuContribution, MenuSlot, PluginLogEntry, RendererTarget,
    StatusItemState, UiNode, ViewContribution, ViewSlot, apply_ui_patches,
};

const MAX_UI_LOGS: usize = 400;

/// 单个动态插件视图的前端缓存态。
#[derive(Debug, Clone, Default)]
pub struct PluginViewState {
    pub root: Option<UiNode>,
    pub error: Option<String>,
    pub loading: bool,
}

/// `PluginUiStore` 全局句柄。
#[derive(Clone)]
pub struct PluginUiHandle(pub Entity<PluginUiStore>);

impl Global for PluginUiHandle {}

/// 桌面插件统一 UI Store。
pub struct PluginUiStore {
    pub plugins: Vec<DesktopPluginSnapshot>,
    pub themes: Vec<LoadedThemePack>,
    pub locales: Vec<LoadedLocalePack>,
    pub views: BTreeMap<(String, String), PluginViewState>,
    pub status_items: BTreeMap<(String, String), StatusItemState>,
    pub badges: BTreeMap<String, u32>,
    pub pending_consents: VecDeque<ConsentRequest>,
    pub logs: VecDeque<PluginLogEntry>,
    /// 上游 `PluginRuntime::all_ui_hints()` 聚合的受控 UI 插槽声明（8 类 `PluginUiSlot`）。
    pub ui_hints: Vec<PluginUiHintInfo>,
    pub rev: u64,
}

impl Default for PluginUiStore {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginUiStore {
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
            themes: Vec::new(),
            locales: Vec::new(),
            views: BTreeMap::new(),
            status_items: BTreeMap::new(),
            badges: BTreeMap::new(),
            pending_consents: VecDeque::new(),
            logs: VecDeque::new(),
            ui_hints: Vec::new(),
            rev: 0,
        }
    }

    /// 便捷读取全局 `PluginUiHandle`（若未初始化返回 `None`）。
    pub fn handle(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<PluginUiHandle>().map(|h| h.0.clone())
    }

    /// 初始化并挂载全局 `PluginUiStore`。
    pub fn init(cx: &mut App) -> Entity<Self> {
        if let Some(existing) = Self::handle(cx) {
            return existing;
        }
        let ent = cx.new(|_| Self::new());
        cx.set_global(PluginUiHandle(ent.clone()));
        ent
    }

    /// 处理宿主机推送的桌面插件异步事件，并同步主题/语言注册表与视图状态。
    pub fn apply_event(&mut self, event: DesktopUiEvent, cx: &mut Context<Self>) {
        match event {
            DesktopUiEvent::RegistryUpdated {
                plugins,
                themes,
                locales,
            } => {
                // 清理已卸载或已停用插件遗留的视图/状态栏/角标状态，防止悬空引用。
                let active_ids: std::collections::BTreeSet<&str> =
                    plugins.iter().map(|p| p.plugin_id.as_str()).collect();
                self.views
                    .retain(|(pid, _), _| active_ids.contains(pid.as_str()));
                self.status_items
                    .retain(|(pid, _), _| active_ids.contains(pid.as_str()));
                self.badges
                    .retain(|pid, _| active_ids.contains(pid.as_str()));
                self.plugins = plugins;
                self.themes = themes;
                self.locales = locales;
                self.rev = self.rev.saturating_add(1);
            }
            DesktopUiEvent::ViewRendered {
                plugin_id,
                view_id,
                root,
            } => {
                self.views.insert(
                    (plugin_id, view_id),
                    PluginViewState {
                        root: Some(root),
                        error: None,
                        loading: false,
                    },
                );
                self.rev = self.rev.saturating_add(1);
            }
            DesktopUiEvent::ViewPatched {
                plugin_id,
                view_id,
                patches,
            } => {
                if let Some(state) = self.views.get_mut(&(plugin_id, view_id))
                    && let Some(ref mut root) = state.root
                {
                    if let Err(err) = apply_ui_patches(root, &patches) {
                        state.error = Some(err.to_string());
                    }
                    self.rev = self.rev.saturating_add(1);
                }
            }
            DesktopUiEvent::ViewFailed {
                plugin_id,
                view_id,
                error,
            } => {
                self.views.insert(
                    (plugin_id, view_id),
                    PluginViewState {
                        root: None,
                        error: Some(error),
                        loading: false,
                    },
                );
                self.rev = self.rev.saturating_add(1);
            }
            DesktopUiEvent::StatusItemUpdated {
                plugin_id,
                item_id,
                state,
            } => {
                self.status_items.insert((plugin_id, item_id), state);
                self.rev = self.rev.saturating_add(1);
            }
            DesktopUiEvent::BadgeUpdated { plugin_id, count } => {
                match count {
                    Some(n) if n > 0 => {
                        self.badges.insert(plugin_id, n);
                    }
                    _ => {
                        self.badges.remove(&plugin_id);
                    }
                }
                self.rev = self.rev.saturating_add(1);
            }
            DesktopUiEvent::ConsentRequested(req) => {
                if !self
                    .pending_consents
                    .iter()
                    .any(|e| e.plugin_id == req.plugin_id)
                {
                    self.pending_consents.push_back(req);
                    self.rev = self.rev.saturating_add(1);
                }
            }
            DesktopUiEvent::LogAppended(entry) => {
                if self.logs.len() >= MAX_UI_LOGS {
                    self.logs.pop_front();
                }
                self.logs.push_back(entry);
                self.rev = self.rev.saturating_add(1);
            }
            // Toast / OpenView / ComposerPrefill 由 event_pump 拿到 App 引用后协同分发。
            DesktopUiEvent::OpenViewRequested { .. }
            | DesktopUiEvent::ToastRequested { .. }
            | DesktopUiEvent::ComposerPrefillRequested { .. } => {}
        }
        cx.notify();
    }

    /// 取出队首待授权请求。
    pub fn peek_consent(&self) -> Option<&ConsentRequest> {
        self.pending_consents.front()
    }

    /// 弹出当前已处理的授权请求。
    pub fn pop_consent(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        self.pending_consents.retain(|r| r.plugin_id != plugin_id);
        self.rev = self.rev.saturating_add(1);
        cx.notify();
    }

    /// 汇总指定槽位声明的全部视图贡献 `(plugin_id, view)`。
    pub fn views_for_slot(&self, slot: ViewSlot) -> Vec<(String, ViewContribution)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for v in &p.contributes.views {
                if v.slot == slot && v.default_visible {
                    out.push((p.plugin_id.clone(), v.clone()));
                }
            }
        }
        out
    }

    /// 返回全部插件贡献的命令 `(plugin_id, cmd)`。
    pub fn all_commands(&self) -> Vec<(String, CommandContribution)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for c in &p.contributes.commands {
                out.push((p.plugin_id.clone(), c.clone()));
            }
        }
        out
    }

    /// 返回全部插件贡献的 `@` 提及源 `(plugin_id, spec)`。
    pub fn all_mentions(&self) -> Vec<(String, MentionProviderSpec)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for m in &p.contributes.mentions {
                out.push((p.plugin_id.clone(), m.clone()));
            }
        }
        out
    }

    /// 返回全部插件贡献的 Composer 动作 `(plugin_id, spec)`。
    pub fn all_composer_actions(&self) -> Vec<(String, ComposerActionSpec)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for a in &p.contributes.composer_actions {
                out.push((p.plugin_id.clone(), a.clone()));
            }
        }
        out
    }

    /// 返回指定菜单槽位的动态菜单项。
    pub fn menus_for_slot(&self, slot: MenuSlot) -> Vec<(String, MenuContribution)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for m in &p.contributes.menus {
                if m.menu_id == slot {
                    out.push((p.plugin_id.clone(), m.clone()));
                }
            }
        }
        out.sort_by_key(|(_, m)| m.order);
        out
    }

    /// 返回全部快捷键贡献。
    pub fn all_keybindings(&self) -> Vec<(String, KeybindingContribution)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for k in &p.contributes.keybindings {
                out.push((p.plugin_id.clone(), k.clone()));
            }
        }
        out
    }

    /// 返回全部全局热键贡献。
    pub fn all_hotkeys(&self) -> Vec<(String, HotkeyContribution)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            for h in &p.contributes.hotkeys {
                out.push((p.plugin_id.clone(), h.clone()));
            }
        }
        out
    }

    /// 查找是否有插件接管指定 Markdown 围栏语言。
    pub fn has_fence_renderer(&self, lang: &str) -> bool {
        let needle = lang.trim().to_ascii_lowercase();
        self.plugins.iter().any(|p| {
            p.has_wasm
                && p.contributes.renderers.iter().any(|r| {
                    matches!(&r.target, RendererTarget::Fence { lang: l } if l.eq_ignore_ascii_case(&needle))
                })
        })
    }

    /// 查找是否有插件接管指定工具卡片。
    pub fn has_tool_renderer(&self, tool_name: &str) -> bool {
        self.plugins.iter().any(|p| {
            p.has_wasm
                && p.contributes.renderers.iter().any(|r| {
                    let RendererTarget::ToolCard { pattern } = &r.target else {
                        return false;
                    };
                    if let Some(prefix) = pattern.strip_suffix('*') {
                        tool_name.starts_with(prefix)
                    } else {
                        tool_name == pattern
                    }
                })
        })
    }

    /// 同步上游运行时插件声明的受控 UI 插槽提示（内容未变时不触发重绘）。
    pub fn set_ui_hints(&mut self, hints: Vec<PluginUiHintInfo>, cx: &mut Context<Self>) {
        if self.ui_hints != hints {
            self.ui_hints = hints;
            self.rev = self.rev.saturating_add(1);
            cx.notify();
        }
    }

    /// 按槽位键（如 `"sidebar_panel"` / `"status_bar"` / `"command_palette"` /
    /// `"tool_result_card"` / `"settings_panel"`）筛选已挂载的受控 UI 插槽条目。
    pub fn ui_hints_for_slot(&self, slot: &str) -> Vec<PluginUiHintInfo> {
        self.ui_hints
            .iter()
            .filter(|h| h.slot == slot)
            .cloned()
            .collect()
    }

    /// 汇总所有插件贡献的应用角标总数。
    pub fn total_badge_count(&self) -> u32 {
        self.badges
            .values()
            .copied()
            .fold(0u32, u32::saturating_add)
    }
}
