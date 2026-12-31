//! 模型设置视图的数据同步、预设创建与表单持久化操作。

#[path = "groups_ops_remote.rs"]
mod remote;

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::SearchableVec;
use gpui_kit::{App, Context, Entity, Focusable as _, Window};
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::editor::{
    self, ProviderFieldsError, ProviderFieldsPatch,
};
use zhuye_desktop_host::services::models::{
    ApiFormat, ConfiguredModelEntry, ProviderPromoSlot, resolve_preset_context,
    supported_formats_for,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::groups_section::{ApiFormatOption, GroupsSectionView};

impl GroupsSectionView {
    /// 从宿主机重新拉取 `ZhuyeConfig` 与 UI 侧车目录，并选中默认或首个供应商。
    pub fn reload_from_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let (cfg, catalog) = services::config::load_config_and_catalog(&host.agent);
        self.cfg = cfg;
        self.catalog = catalog;
        self.pool_status = services::runtime_status::credential_pool_status(&host.agent);
        self.error = None;

        let target = self
            .selected_id
            .clone()
            .filter(|sid| self.cfg.model_group.iter().any(|g| &g.id == sid))
            .or_else(|| {
                self.cfg
                    .active
                    .group
                    .clone()
                    .filter(|sid| self.cfg.model_group.iter().any(|g| &g.id == sid))
            })
            .or_else(|| self.cfg.model_group.first().map(|g| g.id.clone()));

        if let Some(id) = target {
            self.select_group(id, window, cx);
        } else {
            self.selected_id = None;
            self.clear_inputs(window, cx);
        }
        self.sync_routing_inputs(window, cx);
        cx.notify();
    }

    /// 选中左侧栏中的某个供应商并刷新右侧表单内容。
    pub fn select_group(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_id = Some(id.clone());
        self.error = None;
        self.notice = None;
        if let Some(group) = self.cfg.model_group.iter().find(|g| g.id == id).cloned() {
            self.populate_inputs_from_group(&group, window, cx);
        }
        cx.notify();
    }

    fn populate_inputs_from_group(
        &mut self,
        group: &ModelGroupSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.suppress_sync = true;
        let fmt = ApiFormat::from_group(&group.endpoint, group.responses_api);
        self.api_format = fmt;
        let preset_id = self
            .catalog
            .providers
            .get(&group.id)
            .and_then(|m| m.preset_id.clone());
        let ctx = resolve_preset_context(group, preset_id.as_deref());
        self.set_format_options(
            supported_formats_for(ctx.as_ref(), group.base_url.as_deref().unwrap_or(""), fmt),
            fmt,
            window,
            cx,
        );
        let id = group.id.clone();
        let label = group.label.clone().unwrap_or_default();
        let url = group.base_url.clone().unwrap_or_default();
        let key = group.api_key.clone().unwrap_or_default();
        let ac = group
            .auto_compact
            .map(|v| format!("{v:.2}"))
            .unwrap_or_default();

        self.in_id.update(cx, |st, cx| st.set_value(id, window, cx));
        self.in_label
            .update(cx, |st, cx| st.set_value(label, window, cx));
        self.in_base_url
            .update(cx, |st, cx| st.set_value(url, window, cx));
        self.in_api_key
            .update(cx, |st, cx| st.set_value(key, window, cx));
        self.in_auto_compact
            .update(cx, |st, cx| st.set_value(ac, window, cx));
        self.suppress_sync = false;
    }

    /// 用给定的协议集合重建「API 格式」下拉项并选中指定格式（调用方需已置 `suppress_sync`）。
    ///
    /// 预设供应商且 Base URL 为官方端点时仅列该平台实际提供端点的协议（如 GLM 无 Gemini / Ollama），
    /// 自定义供应商或自定义代理 URL 时放开全量协议。
    fn set_format_options(
        &mut self,
        formats: Vec<ApiFormat>,
        selected: ApiFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.format_options = formats.clone();
        let items: Vec<ApiFormatOption> = formats
            .into_iter()
            .map(|format| ApiFormatOption { format })
            .collect();
        let row = self
            .format_options
            .iter()
            .position(|f| *f == selected)
            .unwrap_or(0);
        self.format_select.update(cx, |st, cx| {
            st.set_items(SearchableVec::new(items), window, cx);
            st.set_selected_index(
                Some(IndexPath {
                    section: 0,
                    row,
                    column: 0,
                }),
                window,
                cx,
            );
        });
    }

    /// 恢复「API 格式」下拉为全量协议并选中指定格式。
    fn set_all_format_options(
        &mut self,
        selected: ApiFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_format_options(ApiFormat::ALL.to_vec(), selected, window, cx);
    }

    /// 读取当前「API 格式」下拉包含的协议集合快照（供渲染判定与测试断言）。
    pub fn current_format_options(&self) -> &[ApiFormat] {
        &self.format_options
    }

    fn clear_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suppress_sync = true;
        self.api_format = ApiFormat::OpenAiChat;
        self.set_all_format_options(ApiFormat::OpenAiChat, window, cx);
        for input in [
            &self.in_id,
            &self.in_label,
            &self.in_base_url,
            &self.in_api_key,
            &self.in_auto_compact,
        ] {
            input.update(cx, |st, cx| st.set_value(String::new(), window, cx));
        }
        self.suppress_sync = false;
    }

    /// 点击具体变体预设后创建新供应商组并切回详情页编辑。
    pub fn create_from_preset(
        &mut self,
        preset_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_zh = cx
            .try_global::<I18nState>()
            .is_none_or(|st| st.locale == Locale::ZhCn);
        let Some(created) =
            editor::add_provider_from_preset(&mut self.cfg, &mut self.catalog, preset_id, is_zh)
        else {
            return;
        };
        self.finish_provider_creation(created, window, cx);
    }

    /// 点击聚合品牌卡片后创建新供应商组并切回详情页编辑。
    pub fn create_from_family(
        &mut self,
        family_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_zh = cx
            .try_global::<I18nState>()
            .is_none_or(|st| st.locale == Locale::ZhCn);
        let Some(created) =
            editor::add_provider_from_family(&mut self.cfg, &mut self.catalog, family_id, is_zh)
        else {
            return;
        };
        self.finish_provider_creation(created, window, cx);
    }

    fn finish_provider_creation(
        &mut self,
        created: editor::CreatedProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adding_provider = false;
        self.advanced_open = created.is_custom;
        self.select_group(created.id, window, cx);
        self.persist_all(false, cx);
    }

    /// 在详情页切换站点区域（国内/海外）、节点或接入方案变体。
    pub fn switch_preset_variant(
        &mut self,
        variant_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        self.sync_draft_fields_to_group(&gid, cx);
        let is_zh = cx
            .try_global::<I18nState>()
            .is_none_or(|st| st.locale == Locale::ZhCn);
        if !editor::apply_preset_variant(&mut self.cfg, &mut self.catalog, &gid, variant_id, is_zh)
        {
            return;
        }
        if let Some(group) = self.cfg.model_group.iter().find(|g| g.id == gid).cloned() {
            self.populate_inputs_from_group(&group, window, cx);
        }
        self.error = None;
        self.persist_all(false, cx);
    }

    /// 切换 `API 格式` 下拉框时联动官方变体端点（如 OpenCode 切换协议同步路径）。
    pub fn on_api_format_changed(
        &mut self,
        fmt: ApiFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.api_format = fmt;
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        self.sync_draft_fields_to_group(&gid, cx);
        let is_zh = cx
            .try_global::<I18nState>()
            .is_none_or(|st| st.locale == Locale::ZhCn);
        if editor::sync_format_variant_if_official(
            &mut self.cfg,
            &mut self.catalog,
            &gid,
            fmt,
            is_zh,
        ) == Some(true)
        {
            if let Some(group) = self.cfg.model_group.iter().find(|g| g.id == gid).cloned() {
                self.populate_inputs_from_group(&group, window, cx);
            }
            self.error = None;
            self.persist_all(false, cx);
            return;
        }
        self.commit_current_fields(cx);
    }

    fn sync_draft_fields_to_group(&mut self, gid: &str, cx: &Context<Self>) {
        let opt = |ent: &Entity<InputState>| {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        if let Some(group) = self.cfg.model_group.iter_mut().find(|g| g.id == gid) {
            group.label = opt(&self.in_label);
            group.base_url = opt(&self.in_base_url);
            group.api_key = opt(&self.in_api_key);
            group.auto_compact = self
                .in_auto_compact
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| *v > 0.0 && *v <= 1.0);
        }
    }

    /// 点击顶部广告位后自动填入供应商 Base URL 与协议格式，并聚焦 API Key 输入框等待用户填写。
    pub fn apply_promo_slot(
        &mut self,
        slot: &ProviderPromoSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_adding = self.adding_provider;
        self.adding_provider = false;
        let Some(target_gid) = editor::apply_promo_slot(
            &mut self.cfg,
            &mut self.catalog,
            slot,
            self.selected_id.as_deref(),
            was_adding,
        ) else {
            return;
        };
        if was_adding || self.selected_id.is_none() {
            self.advanced_open = false;
            self.select_group(target_gid, window, cx);
        }

        self.suppress_sync = true;
        self.api_format = slot.api_format;
        self.set_all_format_options(slot.api_format, window, cx);
        self.in_base_url
            .update(cx, |st, cx| st.set_value(slot.base_url.clone(), window, cx));
        self.suppress_sync = false;

        self.commit_current_fields(cx);
        self.notice = Some(tr_vars(
            "settings.models.promoApplied",
            &[("name", slot.title.clone())],
            cx,
        ));
        self.in_api_key.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// 切换当前供应商的启用状态（影响对话模型列表可见性）。
    pub fn toggle_provider_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        editor::toggle_provider_enabled(&mut self.catalog, &gid, enabled);
        self.persist_all(false, cx);
    }

    /// 将当前选中的供应商设为全局默认活跃模型组。
    pub fn set_selected_as_default(&mut self, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        self.cfg.active.group = Some(gid);
        self.cfg.active.credential = None;
        if let Some(routing) = self.cfg.routing.as_mut() {
            routing.main.primary = None;
        }
        self.persist_all(true, cx);
    }

    /// 将右侧表单（Base URL / API 格式 / API Key / 高级标识）写入配置并热重载。
    pub fn commit_current_fields(&mut self, cx: &mut Context<Self>) {
        let Some(old_gid) = self.selected_id.clone() else {
            return;
        };
        let opt = |ent: &Entity<InputState>| {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let patch = ProviderFieldsPatch {
            new_id: self.in_id.read(cx).value().trim().to_string(),
            format: self.api_format,
            label: opt(&self.in_label),
            base_url: opt(&self.in_base_url),
            api_key: opt(&self.in_api_key),
            auto_compact: self
                .in_auto_compact
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| *v > 0.0 && *v <= 1.0),
        };
        match editor::update_provider_fields(&mut self.cfg, &mut self.catalog, &old_gid, patch) {
            Ok(updated_id) => {
                self.selected_id = Some(updated_id);
                self.error = None;
                self.persist_all(false, cx);
            }
            Err(ProviderFieldsError::InvalidId) => {
                self.error = Some(tr("settings.groups.idInvalid", cx));
                cx.notify();
            }
            Err(ProviderFieldsError::DuplicateId(dup)) => {
                self.error = Some(tr_vars("settings.groups.alreadyExists", &[("id", dup)], cx));
                cx.notify();
            }
            Err(ProviderFieldsError::GroupMissing) => {}
        }
    }

    /// 新增或更新指定供应商名下的某条模型配置。
    pub fn upsert_model_entry(
        &mut self,
        group_id: &str,
        original_id: Option<&str>,
        entry: ConfiguredModelEntry,
        cx: &mut Context<Self>,
    ) {
        editor::upsert_model_entry(&mut self.catalog, group_id, original_id, entry);
        self.persist_all(true, cx);
    }

    /// 切换单个模型的启用开关并立即保存。
    pub fn toggle_model_enabled(&mut self, model_id: &str, enabled: bool, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        if editor::toggle_model_enabled(&mut self.catalog, &gid, model_id, enabled) {
            self.persist_all(false, cx);
        }
    }

    /// 删除模型列表中的一条模型条目。
    pub fn delete_model_entry(&mut self, model_id: &str, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        if editor::delete_model_entry(&mut self.catalog, &gid, model_id) {
            self.model_test_status.remove(&(gid, model_id.to_string()));
            self.persist_all(false, cx);
        }
    }

    /// 删除当前选中的供应商并切到下一个可用项。
    pub fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.selected_id.clone() else {
            return;
        };
        let next = editor::delete_provider(&mut self.cfg, &mut self.catalog, &sid);
        self.selected_id = None;
        self.advanced_open = false;
        if let Some(first) = next {
            self.select_group(first, window, cx);
        } else {
            self.clear_inputs(window, cx);
        }
        self.persist_all(true, cx);
    }

    pub(in crate::ui::settings) fn persist_all(
        &mut self,
        show_toast: bool,
        cx: &mut Context<Self>,
    ) {
        self.catalog.sync_to_zhuye_config(&mut self.cfg);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            cx.notify();
            return;
        };
        let cfg_out = self.cfg.clone();
        let cat_out = self.catalog.clone();
        self.busy = true;
        cx.notify();

        let saved_new_prompt = cx
            .try_global::<crate::stores::PreferencesStore>()
            .and_then(|prefs| crate::stores::policy::read_prompt_selection(prefs, None));
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    if let Some(sel) = saved_new_prompt.as_ref() {
                        services::prompts::sync_unbound_prompt_selection(&agent, sel);
                    }
                    services::config::save_config_and_catalog(&agent, cfg_out, cat_out).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                    Ok(Ok(())) if show_toast => {
                        push_saved_toast(cx);
                        crate::ui::nav::NavController::notify_model_config_changed(cx);
                    }
                    Ok(Ok(())) => {
                        crate::ui::nav::NavController::notify_model_config_changed(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn push_saved_toast(cx: &mut App) {
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        h.0.update(cx, |s, cx| {
            let msg = tr("common.saved", cx);
            s.push_toast(ToastKind::Success, msg, cx);
        });
    }
}
