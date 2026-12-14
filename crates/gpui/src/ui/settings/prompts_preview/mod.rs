//! 设置页「内置提示词」预览主视图（左栏目录检索 + 右栏完整 Markdown 预览）。

pub(super) mod prompts_preview_catalog;
pub(super) mod prompts_preview_detail;
#[cfg(all(test, feature = "test-support"))]
mod prompts_preview_tests;

use std::collections::BTreeSet;

use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled, Window, div, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::prompts::{BuiltinPromptPreview, PromptCatalogSnapshot};

use crate::app::HostRuntime;
use crate::i18n::I18nState;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::input::prompt_picker_state::{extra_prompt_layers, group_id_for_profile};
use crate::ui::nav::NavController;
use crate::ui::primitives::{theme, tr};
use crate::ui::settings::prompts_preview_catalog::render_preview_catalog_sidebar;
use crate::ui::settings::prompts_preview_detail::{
    render_preview_detail_header, render_preview_empty_notice,
};
use crate::widgets::markdown::MessageMarkdownView;

/// 设置页内嵌「内置提示词」两栏浏览视图。
pub struct PromptsPreviewView {
    pub(crate) search_input: Entity<InputState>,
    pub(crate) catalog: PromptCatalogSnapshot,
    pub(crate) selected_profile: String,
    pub(crate) preview: Option<BuiltinPromptPreview>,
    pub(crate) show_inherited: bool,
    pub(crate) include_tools: bool,
    pub(crate) expanded_groups: BTreeSet<String>,
    pub(crate) rendered_markdown: String,
    pub(crate) visible_sections: usize,
    pub(crate) visible_chars: usize,
    md_view: Entity<MessageMarkdownView>,
}

impl PromptsPreviewView {
    /// 构造内置提示词预览视图并默认定位到当前生效方案（无则定位 `default`）。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph = tr("settings.promptsPreview.searchPlaceholder", cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        cx.observe(&search_input, |_, _, cx| cx.notify()).detach();
        cx.observe_global_in::<I18nState>(window, |this, window, cx| {
            let ph = tr("settings.promptsPreview.searchPlaceholder", cx);
            this.search_input
                .update(cx, |st, cx| st.set_placeholder(ph, window, cx));
            this.rebuild_markdown(cx);
            cx.notify();
        })
        .detach();
        let nav = NavController::entity(cx);
        cx.observe(&nav, |this, _, cx| {
            this.reload_catalog(cx);
        })
        .detach();
        if let Some(store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&store, |this, _, cx| {
                this.reload_catalog(cx);
            })
            .detach();
        }
        let md_view =
            cx.new(|_| MessageMarkdownView::new("settings-prompts-preview-md", "", false, None));
        let mut this = Self {
            search_input,
            catalog: PromptCatalogSnapshot::default(),
            selected_profile: "default".to_string(),
            preview: None,
            show_inherited: true,
            include_tools: false,
            expanded_groups: BTreeSet::new(),
            rendered_markdown: String::new(),
            visible_sections: 0,
            visible_chars: 0,
            md_view,
        };
        this.init_from_host(cx);
        this
    }

    fn init_from_host(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.catalog = services::prompts::list_prompt_catalog(&host.agent);
        let initial = self.active_profile_id(cx);
        self.select_profile(initial, cx);
    }

    /// 刷新目录快照与当前选中方案的正文预览。
    pub fn reload_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.catalog = services::prompts::list_prompt_catalog(&host.agent);
        self.load_selected_preview(cx);
        cx.notify();
    }

    /// 选中指定提示词方案并更新右侧 Markdown 渲染。
    pub fn select_profile(&mut self, profile: String, cx: &mut Context<Self>) {
        self.selected_profile = profile.clone();
        self.show_inherited = profile == "default";
        if let Some(gid) = group_id_for_profile(&self.catalog.groups, &profile) {
            self.expanded_groups.insert(gid.to_string());
        }
        self.load_selected_preview(cx);
        cx.notify();
    }

    /// 展开或收起左侧多模型厂商分组。
    pub(crate) fn toggle_group(&mut self, group_id: &str, cx: &mut Context<Self>) {
        if !self.expanded_groups.remove(group_id) {
            self.expanded_groups.insert(group_id.to_string());
        }
        cx.notify();
    }

    /// 切换「仅本方案定制 / 全部合并」视图模式。
    pub(crate) fn set_show_inherited(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.show_inherited != show {
            self.show_inherited = show;
            self.rebuild_markdown(cx);
            cx.notify();
        }
    }

    /// 切换是否展示 `tool.*` 工具说明段落。
    pub(crate) fn toggle_include_tools(&mut self, cx: &mut Context<Self>) {
        self.include_tools = !self.include_tools;
        self.rebuild_markdown(cx);
        cx.notify();
    }

    /// 复制当前右侧展示的完整提示词文本到系统剪贴板并弹轻提示。
    pub(crate) fn copy_current_prompt(&self, cx: &mut Context<Self>) {
        if self.rendered_markdown.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.rendered_markdown.clone()));
        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
            let msg = tr("settings.promptsPreview.copied", cx);
            h.0.update(cx, |store, cx| {
                store.push_toast(ToastKind::Success, msg, cx);
            });
        }
    }

    /// 计算当前会话/模型实际生效的 profile 标识（用于在左栏高亮「当前生效」）。
    pub(crate) fn active_profile_id(&self, cx: &App) -> String {
        if let Some(profile) = cx
            .try_global::<AgentStoreHandle>()
            .and_then(|h| h.0.read(cx).state().prompt().map(|p| p.profile.clone()))
            .filter(|p| !p.is_empty() && p != "auto")
        {
            return profile;
        }
        if !self.catalog.profile.is_empty() {
            return self.catalog.profile.clone();
        }
        "default".to_string()
    }

    /// 返回左侧目录中不在内置分组内的用户自定义层列表。
    pub(crate) fn custom_layers(&self) -> Vec<String> {
        extra_prompt_layers(&self.catalog.available, &self.catalog.groups)
    }

    fn load_selected_preview(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let preview =
            services::prompts::preview_prompt_profile(&host.agent, &self.selected_profile);
        self.preview = Some(preview);
        self.rebuild_markdown(cx);
    }

    fn rebuild_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = self.preview.as_ref() else {
            self.rendered_markdown.clear();
            self.visible_sections = 0;
            self.visible_chars = 0;
            self.md_view
                .update(cx, |v, cx| v.set_markdown("", false, cx));
            return;
        };
        let is_default = preview.profile == "default";
        let tag_override = tr("settings.promptsPreview.tagOverride", cx);
        let tag_inherited = tr("settings.promptsPreview.tagInherited", cx);
        let mut blocks: Vec<String> = Vec::new();
        let mut char_total = 0usize;
        for sec in &preview.sections {
            if !self.include_tools && sec.key.starts_with("tool.") {
                continue;
            }
            if !is_default && !self.show_inherited && !sec.is_override {
                continue;
            }
            char_total += sec.content.chars().count();
            let header = if is_default {
                format!("## `{}`", sec.key)
            } else if sec.is_override {
                format!("## `{}` · {tag_override}", sec.key)
            } else {
                format!("## `{}` · {tag_inherited}", sec.key)
            };
            blocks.push(format!("{header}\n\n{}", sec.content.trim()));
        }
        self.visible_sections = blocks.len();
        self.visible_chars = char_total;
        self.rendered_markdown = blocks.join("\n\n---\n\n");
        let md = self.rendered_markdown.clone();
        self.md_view
            .update(cx, |v, cx| v.set_markdown(&md, false, cx));
    }
}

impl Render for PromptsPreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let active_profile = self.active_profile_id(cx);
        let sidebar = render_preview_catalog_sidebar(self, &active_profile, &t, cx);
        let header = render_preview_detail_header(self, &active_profile, &t, cx);

        div()
            .id("zhuye-settings-prompts-preview")
            .debug_selector(|| "zhuye-settings-prompts-preview".into())
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(header)
                    .child(
                        div()
                            .id("prompts-preview-body-scroll")
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .overflow_y_scrollbar()
                            .px(px(20.0))
                            .py(px(16.0))
                            .child(if self.visible_sections == 0 {
                                render_preview_empty_notice(&t, cx)
                            } else {
                                div()
                                    .w_full()
                                    .min_w(px(0.0))
                                    .child(self.md_view.clone())
                                    .into_any_element()
                            }),
                    ),
            )
    }
}
