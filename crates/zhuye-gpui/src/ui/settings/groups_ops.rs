//! 模型设置视图的数据同步、预设创建与表单持久化操作。

#[path = "groups_ops_remote.rs"]
mod remote;

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputState;
use gpui_kit::{App, Context, Entity, Focusable as _, Window};
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::{
    ApiFormat, ConfiguredModelEntry, ModelProvidersUiCatalog, ProviderPromoSlot, ProviderUiMeta,
    find_preset, next_unique_group_id,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::groups_section::GroupsSectionView;

impl GroupsSectionView {
    /// 从宿主机重新拉取 `ZhuyeConfig` 与 UI 侧车目录，并选中默认或首个供应商。
    pub fn reload_from_host(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let mut cfg = host.agent.cfg().read().clone();
        let mut catalog = if let Some(path) = &self.catalog_path {
            ModelProvidersUiCatalog::load_from(path)
        } else if self.persist_host_disk {
            ModelProvidersUiCatalog::load_default()
        } else {
            ModelProvidersUiCatalog::default()
        };
        if catalog.reconcile_with_config(&cfg) {
            if let Some(path) = &self.catalog_path {
                let _ = catalog.save_to(path);
            } else if self.persist_host_disk {
                let _ = catalog.save_default();
            }
        }
        catalog.sync_to_zhuye_config(&mut cfg);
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
        let fmt_idx = ApiFormat::ALL.iter().position(|c| *c == fmt).unwrap_or(1);
        self.format_select.update(cx, |st, cx| {
            let ix = IndexPath {
                section: 0,
                row: fmt_idx,
                column: 0,
            };
            st.set_selected_index(Some(ix), window, cx);
        });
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

    fn clear_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.suppress_sync = true;
        self.api_format = ApiFormat::OpenAiChat;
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

    /// 点击预设卡片后创建新的供应商组并切回详情页编辑。
    pub fn create_from_preset(
        &mut self,
        preset_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(preset) = find_preset(preset_id) else {
            return;
        };
        let is_zh = cx
            .try_global::<I18nState>()
            .is_none_or(|st| st.locale == Locale::ZhCn);
        let new_id = next_unique_group_id(preset.id, &self.cfg.model_group);
        let label = if preset.is_custom {
            new_id.clone()
        } else {
            preset.display_name(is_zh).to_string()
        };
        let (endpoint, responses_api) = preset.default_format.to_endpoint_and_responses();
        let models: Vec<ConfiguredModelEntry> = preset
            .default_models
            .iter()
            .map(|id| ConfiguredModelEntry::from_model_id(*id, true))
            .collect();
        let default_model = models.first().map(|m| m.id.clone());

        self.cfg.model_group.push(ModelGroupSection {
            id: new_id.clone(),
            label: Some(label),
            endpoint: endpoint.to_string(),
            base_url: (!preset.default_base_url.is_empty())
                .then(|| preset.default_base_url.to_string()),
            api_key: None,
            model: default_model,
            responses_api,
            ..Default::default()
        });
        if self.cfg.active.group.is_none() {
            self.cfg.active.group = Some(new_id.clone());
        }
        self.catalog.providers.insert(
            new_id.clone(),
            ProviderUiMeta {
                enabled: true,
                preset_id: (!preset.is_custom).then(|| preset.id.to_string()),
                icon_key: Some(preset.icon_key.to_string()),
                models,
            },
        );
        self.adding_provider = false;
        self.advanced_open = preset.is_custom;
        self.select_group(new_id, window, cx);
        self.persist_all(false, cx);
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
        if was_adding || self.selected_id.is_none() {
            let new_id = next_unique_group_id(&slot.id, &self.cfg.model_group);
            let (ep, resp) = slot.api_format.to_endpoint_and_responses();
            self.cfg.model_group.push(ModelGroupSection {
                id: new_id.clone(),
                label: Some(slot.title.clone()),
                endpoint: ep.to_string(),
                base_url: Some(slot.base_url.clone()),
                responses_api: resp,
                ..Default::default()
            });
            if self.cfg.active.group.is_none() {
                self.cfg.active.group = Some(new_id.clone());
            }
            self.catalog.providers.insert(
                new_id.clone(),
                ProviderUiMeta {
                    enabled: true,
                    preset_id: None,
                    icon_key: (!slot.icon_key.trim().is_empty()).then(|| slot.icon_key.clone()),
                    models: Vec::new(),
                },
            );
            self.advanced_open = false;
            self.select_group(new_id, window, cx);
        }

        self.suppress_sync = true;
        let fmt_idx = ApiFormat::ALL
            .iter()
            .position(|c| *c == slot.api_format)
            .unwrap_or(1);
        self.api_format = slot.api_format;
        self.format_select.update(cx, |st, cx| {
            let ix = IndexPath {
                section: 0,
                row: fmt_idx,
                column: 0,
            };
            st.set_selected_index(Some(ix), window, cx);
        });
        self.in_base_url
            .update(cx, |st, cx| st.set_value(slot.base_url.clone(), window, cx));
        self.suppress_sync = false;

        if let Some(gid) = self.selected_id.clone() {
            let meta = self.catalog.providers.entry(gid).or_default();
            for model_id in &slot.default_models {
                if !meta.models.iter().any(|m| m.id == *model_id) {
                    meta.models
                        .push(ConfiguredModelEntry::from_model_id(model_id, true));
                }
            }
        }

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
        self.catalog.providers.entry(gid).or_default().enabled = enabled;
        self.persist_all(false, cx);
    }

    /// 将当前选中的供应商设为全局默认活跃模型组。
    pub fn set_selected_as_default(&mut self, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        self.cfg.active.group = Some(gid);
        self.persist_all(true, cx);
    }

    /// 将右侧表单（Base URL / API 格式 / API Key / 高级标识）写入配置并热重载。
    pub fn commit_current_fields(&mut self, cx: &mut Context<Self>) {
        let Some(old_gid) = self.selected_id.clone() else {
            return;
        };
        let new_id = self.in_id.read(cx).value().trim().to_string();
        if !ModelGroupSection::is_valid_id(&new_id) {
            self.error = Some(tr("settings.groups.idInvalid", cx));
            cx.notify();
            return;
        }
        if new_id != old_gid && self.cfg.model_group.iter().any(|g| g.id == new_id) {
            self.error = Some(tr_vars(
                "settings.groups.alreadyExists",
                &[("id", new_id)],
                cx,
            ));
            cx.notify();
            return;
        }

        let opt = |ent: &Entity<InputState>| {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let (endpoint, responses_api) = self.api_format.to_endpoint_and_responses();
        let label = opt(&self.in_label);
        let base_url = opt(&self.in_base_url);
        let api_key = opt(&self.in_api_key);
        let auto_compact = self
            .in_auto_compact
            .read(cx)
            .value()
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| *v > 0.0 && *v <= 1.0);

        let Some(slot) = self.cfg.model_group.iter_mut().find(|g| g.id == old_gid) else {
            return;
        };
        slot.id = new_id.clone();
        slot.label = label;
        slot.endpoint = endpoint.to_string();
        slot.responses_api = responses_api;
        slot.base_url = base_url;
        slot.api_key = api_key;
        slot.auto_compact = auto_compact;

        if new_id != old_gid {
            if self.cfg.active.group.as_deref() == Some(&old_gid) {
                self.cfg.active.group = Some(new_id.clone());
            }
            if let Some(meta) = self.catalog.providers.remove(&old_gid) {
                self.catalog.providers.insert(new_id.clone(), meta);
            }
            self.selected_id = Some(new_id);
        }
        self.error = None;
        self.persist_all(false, cx);
    }

    /// 新增或更新指定供应商名下的某条模型配置。
    pub fn upsert_model_entry(
        &mut self,
        group_id: &str,
        original_id: Option<&str>,
        entry: ConfiguredModelEntry,
        cx: &mut Context<Self>,
    ) {
        let meta = self
            .catalog
            .providers
            .entry(group_id.to_string())
            .or_default();
        let target_key = original_id.unwrap_or(&entry.id);
        if let Some(existing) = meta.models.iter_mut().find(|m| m.id == target_key) {
            *existing = entry;
        } else if let Some(dup) = meta.models.iter_mut().find(|m| m.id == entry.id) {
            *dup = entry;
        } else {
            meta.models.push(entry);
        }
        self.persist_all(true, cx);
    }

    /// 切换单个模型的启用开关并立即保存。
    pub fn toggle_model_enabled(&mut self, model_id: &str, enabled: bool, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        if let Some(meta) = self.catalog.providers.get_mut(&gid)
            && let Some(entry) = meta.models.iter_mut().find(|m| m.id == model_id)
        {
            entry.enabled = enabled;
            self.persist_all(false, cx);
        }
    }

    /// 删除模型列表中的一条模型条目。
    pub fn delete_model_entry(&mut self, model_id: &str, cx: &mut Context<Self>) {
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        if let Some(meta) = self.catalog.providers.get_mut(&gid) {
            meta.models.retain(|m| m.id != model_id);
            self.model_test_status.remove(&(gid, model_id.to_string()));
            self.persist_all(false, cx);
        }
    }

    /// 删除当前选中的供应商并切到下一个可用项。
    pub fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.selected_id.clone() else {
            return;
        };
        self.cfg.model_group.retain(|g| g.id != sid);
        self.catalog.providers.remove(&sid);
        if self.cfg.active.group.as_deref() == Some(&sid) {
            self.cfg.active.group = self.cfg.model_group.first().map(|g| g.id.clone());
        }
        self.selected_id = None;
        self.advanced_open = false;
        if let Some(first) = self.cfg.model_group.first().map(|g| g.id.clone()) {
            self.select_group(first, window, cx);
        } else {
            self.clear_inputs(window, cx);
        }
        self.persist_all(true, cx);
    }

    pub(super) fn persist_all(&mut self, show_toast: bool, cx: &mut Context<Self>) {
        self.catalog.sync_to_zhuye_config(&mut self.cfg);
        let save_res = if let Some(path) = &self.catalog_path {
            self.catalog.save_to(path)
        } else if self.persist_host_disk {
            self.catalog.save_default()
        } else {
            Ok(())
        };
        if let Err(err) = save_res {
            self.error = Some(err.msg);
            cx.notify();
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            cx.notify();
            return;
        };
        if !self.persist_host_disk {
            *host.agent.cfg().write() = self.cfg.clone();
            crate::ui::nav::NavController::notify_workspace_changed(cx);
            if show_toast {
                push_saved_toast(cx);
            }
            cx.notify();
            return;
        }
        let Ok(toml) = toml::to_string_pretty(&self.cfg) else {
            self.error = Some("Serialize config failed".into());
            cx.notify();
            return;
        };
        self.busy = true;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move { services::config::save_config(&host.agent, &toml).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                    Ok(Ok(())) if show_toast => {
                        push_saved_toast(cx);
                        crate::ui::nav::NavController::notify_workspace_changed(cx);
                    }
                    Ok(Ok(())) => {
                        crate::ui::nav::NavController::notify_workspace_changed(cx);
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
            crate::stores::reducer::push_toast(
                &mut s.state,
                ToastKind::Success,
                tr("common.saved", cx),
            );
            cx.notify();
        });
    }
}
