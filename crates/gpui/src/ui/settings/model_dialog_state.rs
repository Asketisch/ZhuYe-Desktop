//! 「添加模型 / 编辑模型」弹窗表单状态、智能推导与表单校验（内部子模块）。

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::{App, AppContext as _, Context, Entity, FocusHandle, Focusable, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::{
    ApiFormat, ConfiguredModelEntry, ModelCapabilityFlags, ModelInputFlags, ProviderModelInfo,
    smart_model_defaults,
};

use crate::app::HostRuntime;
use crate::ui::primitives::tr;

pub(super) const ALL_EFFORT_TIERS: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra"];

/// 当前供应商接口上下文（用于添加/编辑模型弹窗内按模型组凭据或表单端直连拉取模型清单）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderEndpointCtx {
    pub group_id: Option<String>,
    pub base_url: String,
    pub api_key: String,
    pub format: ApiFormat,
}

/// 单模型弹窗的受控表单状态（在打开 Dialog 前创建以保证重绘幂等）。
pub struct ModelDialogState {
    pub is_edit: bool,
    pub smart_config: bool,
    pub provider_ctx: Option<ProviderEndpointCtx>,
    pub fetched_models: Vec<ProviderModelInfo>,
    pub fetching_models: bool,
    pub fetch_error: Option<String>,
    pub selected_remote_id: Option<String>,
    pub in_model_filter: Entity<InputState>,
    pub in_model_id: Entity<InputState>,
    pub in_context_window: Entity<InputState>,
    pub in_max_output: Entity<InputState>,
    pub advanced_open: bool,
    pub input_image: bool,
    pub input_video: bool,
    pub input_pdf: bool,
    pub cap_structured_output: bool,
    pub cap_web_search: bool,
    pub cap_system_in_conv: bool,
    pub effort_levels: Vec<String>,
    pub in_effort_mapping: Entity<TextareaState>,
    pub validation_error: Option<String>,
    suppress_smart_sync: bool,
}

#[derive(Clone)]
pub(super) struct DialogSnapshot {
    pub smart_config: bool,
    pub has_provider: bool,
    pub fetching_models: bool,
    pub fetch_error: Option<String>,
    pub fetched_models: Vec<ProviderModelInfo>,
    pub selected_remote_id: Option<String>,
    pub current_model_id: String,
    pub filter_query: String,
    pub advanced_open: bool,
    pub input_image: bool,
    pub input_video: bool,
    pub input_pdf: bool,
    pub cap_structured_output: bool,
    pub cap_web_search: bool,
    pub cap_system_in_conv: bool,
    pub effort_levels: Vec<String>,
    pub validation_error: Option<String>,
}

impl ModelDialogState {
    /// 构建「添加模型」或「编辑模型」表单实体（无远端供应商上下文的兼容入口）。
    pub fn new(
        editing: Option<&ConfiguredModelEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_provider(editing, None, window, cx)
    }

    /// 构建携带供应商连接信息的表单实体，支持直接从提供方拉取模型清单并点选回填默认参数。
    pub fn new_with_provider(
        editing: Option<&ConfiguredModelEntry>,
        provider_ctx: Option<ProviderEndpointCtx>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ph_id = tr("settings.models.modelIdPlaceholder", cx);
        let ph_filter = tr("settings.models.filterPlaceholder", cx);
        let ph_cw = tr("settings.models.contextWindowPlaceholder", cx);
        let ph_out = tr("settings.models.maxOutputPlaceholder", cx);
        let ph_map = tr("settings.models.effortParamPlaceholder", cx);

        let in_model_filter = cx.new(|cx| InputState::new(window, cx).placeholder(ph_filter));
        let in_model_id = cx.new(|cx| InputState::new(window, cx).placeholder(ph_id));
        let in_context_window = cx.new(|cx| InputState::new(window, cx).placeholder(ph_cw));
        let in_max_output = cx.new(|cx| InputState::new(window, cx).placeholder(ph_out));
        let in_effort_mapping = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 10)
                .placeholder(ph_map)
        });

        let mut this = Self {
            is_edit: editing.is_some(),
            smart_config: editing.is_none_or(|e| e.smart_config),
            provider_ctx,
            fetched_models: Vec::new(),
            fetching_models: false,
            fetch_error: None,
            selected_remote_id: None,
            in_model_filter: in_model_filter.clone(),
            in_model_id: in_model_id.clone(),
            in_context_window,
            in_max_output,
            advanced_open: true,
            input_image: editing.is_some_and(|e| e.input.image),
            input_video: editing.is_some_and(|e| e.input.video),
            input_pdf: editing.is_some_and(|e| e.input.pdf),
            cap_structured_output: editing.is_some_and(|e| e.capabilities.structured_output),
            cap_web_search: editing.is_some_and(|e| e.capabilities.web_search),
            cap_system_in_conv: editing.is_some_and(|e| e.capabilities.system_in_conversation),
            effort_levels: editing.map_or_else(Vec::new, |e| e.effort_levels.clone()),
            in_effort_mapping,
            validation_error: None,
            suppress_smart_sync: false,
        };

        if let Some(entry) = editing {
            this.load_entry(entry, window, cx);
        }

        cx.subscribe_in(
            &in_model_id,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) && !this.suppress_smart_sync {
                    this.validation_error = None;
                    if this.smart_config {
                        this.apply_smart_from_input(window, cx);
                    }
                    cx.notify();
                }
            },
        )
        .detach();

        cx.subscribe(&in_model_filter, |_, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        this
    }

    pub(super) fn clone_snapshot(&self, cx: &App) -> DialogSnapshot {
        DialogSnapshot {
            smart_config: self.smart_config,
            has_provider: self.provider_ctx.is_some(),
            fetching_models: self.fetching_models,
            fetch_error: self.fetch_error.clone(),
            fetched_models: self.fetched_models.clone(),
            selected_remote_id: self.selected_remote_id.clone(),
            current_model_id: self.in_model_id.read(cx).value().trim().to_string(),
            filter_query: self.in_model_filter.read(cx).value().trim().to_string(),
            advanced_open: self.advanced_open,
            input_image: self.input_image,
            input_video: self.input_video,
            input_pdf: self.input_pdf,
            cap_structured_output: self.cap_structured_output,
            cap_web_search: self.cap_web_search,
            cap_system_in_conv: self.cap_system_in_conv,
            effort_levels: self.effort_levels.clone(),
            validation_error: self.validation_error.clone(),
        }
    }

    /// 异步向提供方拉取可用模型清单，供用户在弹窗内直接点选并回填默认参数。
    pub fn fetch_provider_models(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.provider_ctx.clone() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.fetching_models = true;
        self.fetch_error = None;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    if let Some(ref gid) = ctx.group_id {
                        services::models::list_group_models(
                            &agent,
                            gid,
                            &ctx.base_url,
                            &ctx.api_key,
                            ctx.format,
                        )
                        .await
                    } else {
                        services::models::list_provider_models_for_format(
                            &agent,
                            &ctx.base_url,
                            &ctx.api_key,
                            ctx.format,
                        )
                        .await
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.fetching_models = false;
                match res {
                    Ok(Ok(result)) => {
                        if result.models.is_empty() {
                            this.fetch_error = Some(tr("settings.models.fetchEmpty", cx));
                        }
                        this.fetched_models = result.models;
                    }
                    Ok(Err(e)) => this.fetch_error = Some(e.msg),
                    Err(e) => this.fetch_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 注入/更新拉取到的提供方模型列表（供单测及离线测试复用）。
    pub fn set_fetched_models(&mut self, models: Vec<ProviderModelInfo>, cx: &mut Context<Self>) {
        self.fetched_models = models;
        self.fetching_models = false;
        self.fetch_error = None;
        cx.notify();
    }

    /// 选中提供方返回列表中的某个模型后，回填模型 ID 及默认窗口、输出上限、视觉与推理等级。
    pub fn apply_selected_provider_model(
        &mut self,
        info: &ProviderModelInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_remote_id = Some(info.id.clone());
        self.validation_error = None;
        self.suppress_smart_sync = true;
        let id_val = info.id.clone();
        self.in_model_id
            .update(cx, |st, cx| st.set_value(id_val, window, cx));

        let smart = smart_model_defaults(&info.id);
        let cw_str = info
            .context_window
            .or(smart.context_window)
            .map(|v| v.to_string())
            .unwrap_or_default();
        let out_str = info
            .max_output_tokens
            .or(smart.max_output_tokens)
            .map(|v| v.to_string())
            .unwrap_or_default();

        self.in_context_window
            .update(cx, |st, cx| st.set_value(cw_str, window, cx));
        self.in_max_output
            .update(cx, |st, cx| st.set_value(out_str, window, cx));
        self.input_image = info.supports_vision.unwrap_or(smart.supports_vision);
        self.effort_levels = info
            .effort_levels
            .clone()
            .filter(|v| !v.is_empty())
            .unwrap_or(smart.effort_levels);
        self.suppress_smart_sync = false;
        cx.notify();
    }

    fn load_entry(
        &mut self,
        entry: &ConfiguredModelEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = entry.id.clone();
        let cw = entry
            .context_window
            .map(|v| v.to_string())
            .unwrap_or_default();
        let max_out = entry
            .max_output_tokens
            .map(|v| v.to_string())
            .unwrap_or_default();
        let mapping = entry.effort_param_mapping.clone();

        self.in_model_id
            .update(cx, |st, cx| st.set_value(id, window, cx));
        self.in_context_window
            .update(cx, |st, cx| st.set_value(cw, window, cx));
        self.in_max_output
            .update(cx, |st, cx| st.set_value(max_out, window, cx));
        self.in_effort_mapping
            .update(cx, |st, cx| st.set_value(mapping, window, cx));
        self.input_image = entry.input.image;
        self.input_video = entry.input.video;
        self.input_pdf = entry.input.pdf;
        self.cap_structured_output = entry.capabilities.structured_output;
        self.cap_web_search = entry.capabilities.web_search;
        self.cap_system_in_conv = entry.capabilities.system_in_conversation;
        self.effort_levels = entry.effort_levels.clone();
    }

    /// 打开「智能配置」时根据当前模型 ID 自动补全目录能力与推理档位。
    pub fn apply_smart_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model_id = self.in_model_id.read(cx).value().trim().to_string();
        if model_id.is_empty() {
            return;
        }
        let defaults = smart_model_defaults(&model_id);
        if let Some(cw) = defaults.context_window {
            self.in_context_window
                .update(cx, |st, cx| st.set_value(cw.to_string(), window, cx));
        }
        if let Some(out) = defaults.max_output_tokens {
            self.in_max_output
                .update(cx, |st, cx| st.set_value(out.to_string(), window, cx));
        }
        self.input_image = defaults.supports_vision;
        if !defaults.effort_levels.is_empty() {
            self.effort_levels = defaults.effort_levels;
        }
        cx.notify();
    }

    /// 重置表单为初始空白状态（若正在编辑已有模型则保留原始 ID 便于重填）。
    pub fn reset_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.smart_config = true;
        if !self.is_edit {
            self.in_model_id
                .update(cx, |st, cx| st.set_value(String::new(), window, cx));
        }
        self.in_context_window
            .update(cx, |st, cx| st.set_value(String::new(), window, cx));
        self.in_max_output
            .update(cx, |st, cx| st.set_value(String::new(), window, cx));
        self.in_effort_mapping
            .update(cx, |st, cx| st.set_value(String::new(), window, cx));
        self.input_image = false;
        self.input_video = false;
        self.input_pdf = false;
        self.cap_structured_output = false;
        self.cap_web_search = false;
        self.cap_system_in_conv = false;
        self.effort_levels.clear();
        self.validation_error = None;
        if self.is_edit {
            self.apply_smart_from_input(window, cx);
        }
        cx.notify();
    }

    /// 将弹窗表单序列化为可持久化条目。
    pub fn build_entry(
        &self,
        prev_enabled: bool,
        cx: &App,
    ) -> Result<ConfiguredModelEntry, String> {
        let id = self.in_model_id.read(cx).value().trim().to_string();
        if id.is_empty() {
            return Err(tr("settings.models.modelIdRequired", cx));
        }
        let context_window = parse_positive_u32(&self.in_context_window.read(cx).value());
        let max_output_tokens = parse_positive_u32(&self.in_max_output.read(cx).value());
        let effort_param_mapping = self.in_effort_mapping.read(cx).value().trim().to_string();
        Ok(ConfiguredModelEntry {
            id,
            enabled: prev_enabled,
            smart_config: self.smart_config,
            context_window,
            max_output_tokens,
            input: ModelInputFlags {
                text: true,
                image: self.input_image,
                video: self.input_video,
                pdf: self.input_pdf,
            },
            capabilities: ModelCapabilityFlags {
                structured_output: self.cap_structured_output,
                web_search: self.cap_web_search,
                system_in_conversation: self.cap_system_in_conv,
            },
            effort_levels: self.effort_levels.clone(),
            effort_param_mapping,
        })
    }
}

fn parse_positive_u32(raw: &str) -> Option<u32> {
    raw.trim().parse::<u32>().ok().filter(|v| *v > 0)
}

impl Focusable for ModelDialogState {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.in_model_id.focus_handle(cx)
    }
}
