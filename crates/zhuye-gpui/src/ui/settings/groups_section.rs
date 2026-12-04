//! 模型设置主视图（顶部标题 + 左侧智谱/自定义供应商列表 + 右侧详情或预设面板）。

use std::collections::HashMap;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{IconName, IndexPath, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, div, px,
};
use zhuye_config::schema::{ModelGroupSection, ZhuyeConfig};
use zhuye_desktop_host::services::models::{
    ApiFormat, ModelProvidersUiCatalog, ProviderPromoSlot, default_promo_slots, is_zhipu_group,
};
use zhuye_desktop_host::services::runtime_status::CredentialPoolStatus;

use crate::stores::preferences::PreferencesStore;
use crate::theme::tokens::RADIUS_LG;
use crate::ui::primitives::{theme, tr};
use crate::ui::settings::groups_detail::render_provider_detail;
use crate::ui::settings::groups_presets::render_add_provider_presets;
use crate::ui::settings::routing_panel::{RoutingPanelInputs, render_routing_panel};

/// API 格式下拉项包装（实现 GPUI Kit `SelectItem` 协议）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiFormatOption {
    pub format: ApiFormat,
}

impl SelectItem for ApiFormatOption {
    type Value = ApiFormat;

    fn title(&self) -> SharedString {
        self.format.label().into()
    }

    fn value(&self) -> &Self::Value {
        &self.format
    }
}

/// 单模型连通性测试状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelTestStatus {
    Testing,
    Ok(String),
    Err(String),
}

/// 模型设置工作台视图实体（宿主配置 + UI 模型侧车双向同步）。
pub struct GroupsSectionView {
    pub cfg: ZhuyeConfig,
    pub catalog: ModelProvidersUiCatalog,
    pub promo_slots: Vec<ProviderPromoSlot>,
    pub pool_status: Vec<CredentialPoolStatus>,
    pub selected_id: Option<String>,
    pub routing_selected: bool,
    pub adding_provider: bool,
    pub advanced_open: bool,
    pub routing_inputs: RoutingPanelInputs,
    pub api_format: ApiFormat,
    pub format_select: Entity<SelectState<SearchableVec<ApiFormatOption>>>,
    pub in_id: Entity<InputState>,
    pub in_label: Entity<InputState>,
    pub in_base_url: Entity<InputState>,
    pub in_api_key: Entity<InputState>,
    pub in_auto_compact: Entity<InputState>,
    pub model_test_status: HashMap<(String, String), ModelTestStatus>,
    pub catalog_path: Option<std::path::PathBuf>,
    pub persist_host_disk: bool,
    pub suppress_sync: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
}

impl GroupsSectionView {
    /// 初始化模型设置视图及表单输入受控实体。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ph_id = tr("settings.groups.phId", cx);
        let ph_label = tr("settings.groups.phLabel", cx);
        let ph_url = tr("settings.models.baseUrlPlaceholder", cx);
        let ph_key = tr("settings.models.apiKeyPlaceholder", cx);

        let in_id = cx.new(|cx| InputState::new(window, cx).placeholder(ph_id));
        let in_label = cx.new(|cx| InputState::new(window, cx).placeholder(ph_label));
        let in_base_url = cx.new(|cx| InputState::new(window, cx).placeholder(ph_url));
        let in_api_key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(ph_key));
        let in_auto_compact = cx.new(|cx| InputState::new(window, cx).placeholder("0.85"));

        let items: Vec<ApiFormatOption> = ApiFormat::ALL
            .iter()
            .copied()
            .map(|format| ApiFormatOption { format })
            .collect();
        let format_select = cx.new(|cx| {
            let ix = IndexPath {
                section: 0,
                row: 1,
                column: 0,
            };
            SelectState::new(SearchableVec::new(items), Some(ix), window, cx)
        });

        for input in [
            &in_base_url,
            &in_api_key,
            &in_label,
            &in_id,
            &in_auto_compact,
        ] {
            cx.subscribe(input, |this, _, ev: &InputEvent, cx| {
                if !this.suppress_sync
                    && matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. })
                {
                    this.commit_current_fields(cx);
                }
            })
            .detach();
        }

        cx.subscribe(
            &format_select,
            |this, _, ev: &SelectEvent<SearchableVec<ApiFormatOption>>, cx| {
                if !this.suppress_sync
                    && let SelectEvent::Confirm(Some(fmt)) = ev
                {
                    this.api_format = *fmt;
                    this.commit_current_fields(cx);
                }
            },
        )
        .detach();

        let routing_inputs = RoutingPanelInputs::new(window, cx);
        let mut view = Self {
            cfg: ZhuyeConfig::default(),
            catalog: ModelProvidersUiCatalog::default(),
            promo_slots: default_promo_slots(),
            pool_status: Vec::new(),
            selected_id: None,
            routing_selected: false,
            adding_provider: false,
            advanced_open: false,
            routing_inputs,
            api_format: ApiFormat::OpenAiChat,
            format_select,
            in_id,
            in_label,
            in_base_url,
            in_api_key,
            in_auto_compact,
            model_test_status: HashMap::new(),
            catalog_path: None,
            persist_host_disk: !cfg!(test),
            suppress_sync: false,
            busy: false,
            error: None,
            notice: None,
        };
        view.reload_from_host(window, cx);
        view
    }

    /// 获取当前选中的供应商配置引用。
    pub fn selected_group(&self) -> Option<&ModelGroupSection> {
        let sid = self.selected_id.as_deref()?;
        self.cfg.model_group.iter().find(|g| g.id == sid)
    }

    /// 提取当前表单中填写的提供方连接信息，供「添加/编辑模型」弹窗直接拉取模型列表。
    pub fn current_provider_ctx(
        &self,
        cx: &gpui_kit::App,
    ) -> crate::ui::settings::model_dialog::state::ProviderEndpointCtx {
        let key_input = self.in_api_key.read(cx).value().trim().to_string();
        let api_key = if key_input.is_empty() {
            self.selected_group()
                .and_then(|g| {
                    g.credentials
                        .iter()
                        .map(|c| c.api_key.trim())
                        .find(|k| !k.is_empty())
                })
                .unwrap_or("")
                .to_string()
        } else {
            key_input
        };
        let base_input = self.in_base_url.read(cx).value().trim().to_string();
        let base_url = if base_input.is_empty() {
            self.selected_group()
                .and_then(|g| g.base_url.as_deref())
                .map(str::trim)
                .unwrap_or("")
                .to_string()
        } else {
            base_input
        };
        crate::ui::settings::model_dialog::state::ProviderEndpointCtx {
            base_url,
            api_key,
            format: self.api_format,
        }
    }

    fn render_page_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(t.fs_2xl))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.fg)
                    .child(tr("settings.models.title", cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(t.fs_sm))
                            .text_color(t.fg_3)
                            .child(tr("settings.models.subtitle", cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Button::new("grp-refresh-btn")
                                    .outline()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .tooltip(tr("settings.models.refreshTooltip", cx))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reload_from_host(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("grp-add-provider-btn")
                                    .primary()
                                    .small()
                                    .icon(IconName::Plus)
                                    .label(tr("settings.models.addProvider", cx))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adding_provider = true;
                                        this.routing_selected = false;
                                        this.error = None;
                                        this.notice = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }
}

impl Render for GroupsSectionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let zhipu_groups: Vec<&ModelGroupSection> = self
            .cfg
            .model_group
            .iter()
            .filter(|g| {
                let preset_id = self
                    .catalog
                    .providers
                    .get(&g.id)
                    .and_then(|m| m.preset_id.as_deref());
                is_zhipu_group(g, preset_id)
            })
            .collect();
        let custom_groups: Vec<&ModelGroupSection> = self
            .cfg
            .model_group
            .iter()
            .filter(|g| {
                let preset_id = self
                    .catalog
                    .providers
                    .get(&g.id)
                    .and_then(|m| m.preset_id.as_deref());
                !is_zhipu_group(g, preset_id)
            })
            .collect();
        let failover_on = cx
            .try_global::<PreferencesStore>()
            .is_none_or(|p| p.snapshot().auto_failover);

        div()
            .id("zhuye-models-settings-root")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.render_page_header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .rounded(px(RADIUS_LG))
                    .bg(t.bg_2)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .overflow_hidden()
                    .child(self.render_left_sidebar(
                        &zhipu_groups,
                        &custom_groups,
                        failover_on,
                        &t,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_hidden()
                            .bg(t.bg_2)
                            .child(if self.adding_provider {
                                render_add_provider_presets(self, &t, cx).into_any_element()
                            } else if self.routing_selected {
                                render_routing_panel(self, &t, cx).into_any_element()
                            } else {
                                render_provider_detail(self, &t, cx).into_any_element()
                            }),
                    ),
            )
    }
}
