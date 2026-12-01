//! 模型组（`[[model_group]]`）表单校验、TOML 持久化与模型拉取/测试对话异步操作。

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Context, Entity, Window};
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::primitives::tr;
use crate::ui::settings::groups_section::GroupsSectionView;

impl GroupsSectionView {
    pub(crate) fn build_group_from_inputs(&self, cx: &App) -> Result<ModelGroupSection, String> {
        let id = self.in_id.read(cx).value().trim().to_string();
        if !ModelGroupSection::is_valid_id(&id) {
            return Err("Group ID invalid (non-empty, no '/' '[' ']' or 'mock')".into());
        }
        let existing = if !self.creating_new {
            self.selected_id
                .as_ref()
                .and_then(|sid| self.cfg.model_group.iter().find(|g| &g.id == sid).cloned())
        } else {
            None
        };
        let mut g = existing.unwrap_or_default();
        g.id = id;
        g.endpoint = self.endpoint.clone();
        let opt = |ent: &Entity<InputState>| {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        g.label = opt(&self.in_label);
        g.base_url = opt(&self.in_base_url);
        g.api_key = opt(&self.in_api_key);
        g.model = opt(&self.in_model);
        let ac_str = self.in_auto_compact.read(cx).value().trim().to_string();
        g.auto_compact = ac_str.parse::<f64>().ok().filter(|v| *v > 0.0 && *v <= 1.0);
        Ok(g)
    }

    pub(crate) fn persist_cfg(&mut self, make_active: Option<String>, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let mut next = self.cfg.clone();
        match self.build_group_from_inputs(cx) {
            Ok(g) => {
                let target_id = g.id.clone();
                if let Some(old_id) = self.selected_id.as_ref().filter(|_| !self.creating_new)
                    && let Some(slot) = next.model_group.iter_mut().find(|x| &x.id == old_id)
                {
                    *slot = g;
                } else {
                    if next.model_group.iter().any(|x| x.id == g.id) {
                        self.error = Some(format!("Group '{}' already exists", g.id));
                        cx.notify();
                        return;
                    }
                    next.model_group.push(g);
                }
                if let Some(act) = make_active {
                    next.active.group = Some(act);
                } else if next.active.group.is_none() {
                    next.active.group = Some(target_id.clone());
                }
                self.selected_id = Some(target_id);
                self.creating_new = false;
            }
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        }
        let Ok(toml) = toml::to_string_pretty(&next) else {
            self.error = Some("Serialize config failed".into());
            cx.notify();
            return;
        };
        self.cfg = next;
        self.save_toml_to_host(host, toml, cx);
    }

    pub(crate) fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sid) = self.selected_id.clone() else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let mut next = self.cfg.clone();
        next.model_group.retain(|g| g.id != sid);
        if next.active.group.as_deref() == Some(&sid) {
            next.active.group = next.model_group.first().map(|g| g.id.clone());
        }
        let Ok(toml) = toml::to_string_pretty(&next) else {
            return;
        };
        self.cfg = next;
        self.selected_id = None;
        if let Some(first) = self.cfg.model_group.first().map(|g| g.id.clone()) {
            self.select_group(first, window, cx);
        } else {
            self.start_new(window, cx);
        }
        self.save_toml_to_host(host, toml, cx);
    }

    pub(crate) fn save_toml_to_host(
        &mut self,
        host: HostRuntime,
        toml: String,
        cx: &mut Context<Self>,
    ) {
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move { services::config::save_config(&host.agent, &toml).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                    h.0.update(cx, |s, cx| {
                        crate::stores::reducer::push_toast(
                            &mut s.state,
                            ToastKind::Success,
                            tr("common.saved", cx),
                        );
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn test_models(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let base = self.in_base_url.read(cx).value().trim().to_string();
        let key = self.in_api_key.read(cx).value().trim().to_string();
        let ep = self.endpoint.clone();
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::models::list_provider_models(&host.agent, &base, &key, &ep).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(r)) => this.fetched_models = r.models,
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn test_chat(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let base = self.in_base_url.read(cx).value().trim().to_string();
        let key = self.in_api_key.read(cx).value().trim().to_string();
        let model = self.in_model.read(cx).value().trim().to_string();
        let ep = self.endpoint.clone();
        self.busy = true;
        self.error = None;
        self.chat_reply = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::models::test_provider_chat(&base, &key, &ep, &model).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(r)) => this.chat_reply = Some(r.reply),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
