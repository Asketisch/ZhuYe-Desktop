//! 插件动态 `[plugins.config]` 表单展开、布尔草稿与保存热重载操作。

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::plugins::PluginUserConfigField;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::primitives::tr;

impl MarketplacePageView {
    /// 展开或收起指定插件的 `user_config` 表单，并按需创建受控输入框实体。
    pub(in crate::ui::knowledge) fn toggle_plugin_cfg_panel(
        &mut self,
        id: String,
        fields: Vec<PluginUserConfigField>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.expanded_plugin_cfg.insert(id.clone()) {
            self.expanded_plugin_cfg.remove(&id);
            cx.notify();
            return;
        }
        for f in fields {
            let key = (id.clone(), f.key.clone());
            if f.field_type == "boolean" {
                self.plugin_bool_drafts
                    .insert(key, f.value.as_bool().unwrap_or(false));
            } else {
                let initial = match &f.value {
                    serde_json::Value::Null => String::new(),
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let masked = f.sensitive;
                let ent = cx.new(|cx| {
                    let mut st = InputState::new(window, cx).masked(masked);
                    st.set_value(initial, window, cx);
                    st
                });
                self.plugin_cfg_inputs.insert(key, ent);
            }
        }
        cx.notify();
    }

    /// 切换配置表单中的布尔开关草稿值。
    pub(in crate::ui::knowledge) fn set_plugin_bool_field(
        &mut self,
        id: String,
        key: String,
        val: bool,
        cx: &mut Context<Self>,
    ) {
        self.plugin_bool_drafts.insert((id, key), val);
        cx.notify();
    }

    /// 校验并持久化 `[plugins.config.<id>]` 至宿主，然后热重载 Plugin v2 运行时。
    pub(in crate::ui::knowledge) fn save_plugin_cfg(
        &mut self,
        id: String,
        fields: Vec<PluginUserConfigField>,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let mut obj = self
            .bundled_plugins
            .iter()
            .find(|b| b.name == id)
            .and_then(|b| b.current_config.as_object().cloned())
            .or_else(|| {
                self.disk_plugin_current_configs
                    .get(&id)
                    .and_then(|v| v.as_object().cloned())
            })
            .unwrap_or_default();
        for f in &fields {
            let key = (id.clone(), f.key.clone());
            if f.field_type == "boolean" {
                let val = self
                    .plugin_bool_drafts
                    .get(&key)
                    .copied()
                    .or_else(|| f.value.as_bool())
                    .unwrap_or(false);
                obj.insert(f.key.clone(), serde_json::Value::Bool(val));
            } else if let Some(ent) = self.plugin_cfg_inputs.get(&key) {
                let raw = ent.read(cx).value().trim().to_string();
                if raw.is_empty() {
                    obj.remove(&f.key);
                } else if f.field_type == "number" {
                    let num = if let Ok(i) = raw.parse::<i64>() {
                        serde_json::json!(i)
                    } else if let Ok(fl) = raw.parse::<f64>() {
                        serde_json::json!(fl)
                    } else {
                        self.error = Some(format!("{}: expected number", f.key));
                        cx.notify();
                        return;
                    };
                    obj.insert(f.key.clone(), num);
                } else {
                    obj.insert(f.key.clone(), serde_json::Value::String(raw));
                }
            }
        }
        let values = serde_json::Value::Object(obj);
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::save_plugin_config(&agent, id, values).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(())) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            let msg = tr("marketplace.configSaved", cx);
                            h.0.update(cx, |s, cx| {
                                s.push_toast(ToastKind::Success, msg, cx);
                            });
                        }
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
