//! 扩展中心宿主异步操作（刷新列表、skills.sh 检索/安装/重扫、插件启停/卸载与 Marketplace 浏览安装）。

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::plugins::{PluginProfile, PluginScope, PluginUserConfigField};

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::primitives::tr;

impl MarketplacePageView {
    /// 异步刷新已安装 Skills、Plugins 与本地注册的 Marketplaces。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let sk = services::skills::list_skills(&agent).await;
                    let cd = services::skills::list_skill_candidates(&agent);
                    let bp = services::plugins::list_bundled_plugins(&agent).await;
                    let pp = services::plugins::get_plugin_profile(&agent);
                    let pc = services::plugins::plugin_capabilities_snapshot(&agent);
                    let pl = services::plugins::list_plugins(&agent).await;
                    let uh = services::plugins::list_plugin_ui_hints(&agent).await;
                    let dc = services::plugins::list_disk_plugin_configs(&agent);
                    let cs = services::plugins::code_search_status(&agent).await;
                    let mk = services::plugins::list_marketplaces(&agent);
                    let cef = services::browser::cef_runtime_status();
                    let pw = services::browser::playwright_cli_status(&agent).await;
                    let presets = services::plugins::list_lfm_model_presets();
                    let local_models = services::plugins::probe_local_models();
                    (
                        (sk, cd, mk),
                        (bp, pp, pc),
                        (pl, uh, dc, cs),
                        (cef, pw, presets, local_models),
                    )
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.loaded = true;
                if let Ok(bundle) = res {
                    let ((sk, cd, mk), (bp, pp, pc), (pl, uh, dc, cs), (cef, pw, presets, lm)) =
                        bundle;
                    this.cef_runtime = cef;
                    this.pw_status = pw;
                    this.release_state.lfm_presets = presets;
                    this.release_state.local_models = lm;
                    match sk {
                        Ok(list) => this.skills = list,
                        Err(e) => this.error = Some(e.msg),
                    }
                    if let Ok(cand) = cd {
                        this.candidates = cand;
                    }
                    this.bundled_plugins = bp;
                    this.plugin_profile = pp;
                    this.plugin_caps = Some(pc);
                    match pl {
                        Ok(list) => this.plugins = list,
                        Err(e) => this.error = Some(e.msg),
                    }
                    this.ui_hints = uh;
                    if let Ok(entries) = dc {
                        let mut fields_map = std::collections::HashMap::new();
                        let mut cur_map = std::collections::HashMap::new();
                        for e in entries {
                            fields_map.insert(e.plugin_id.clone(), e.fields);
                            cur_map.insert(e.plugin_id, e.current_config);
                        }
                        this.disk_plugin_configs = fields_map;
                        this.disk_plugin_current_configs = cur_map;
                    }
                    this.code_search = cs;
                    this.marketplaces = mk;
                    if this.release_state.catalog.is_none() {
                        this.refresh_official_plugins(cx);
                    }
                }
                cx.notify();
            });
            let _ = accel;
        })
        .detach();
    }

    /// 检索 `skills.sh` 远程技能市场结果。
    pub(in crate::ui::knowledge) fn search_skills_market(
        &mut self,
        query: String,
        cx: &mut Context<Self>,
    ) {
        if query.trim().len() < 2 {
            self.market_hits.clear();
            cx.notify();
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move { services::skills::search_skill_market(&query, Some(30)).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(hits)) => {
                        this.market_hits = hits;
                        this.error = None;
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 从 GitHub 仓库或 skills.sh 市场加速安装技能并刷新目录。
    pub(in crate::ui::knowledge) fn install_skill(
        &mut self,
        source: String,
        from_market: bool,
        cx: &mut Context<Self>,
    ) {
        if source.trim().is_empty() {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    if from_market {
                        services::skills::install_skill_from_market_with_accel(
                            &agent, &source, &accel,
                        )
                        .await
                    } else {
                        services::skills::install_skill_with_accel(&agent, &source, &accel).await
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            s.push_toast(ToastKind::Success, "Skill installed".to_string(), cx);
                        });
                    }
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 触发宿主重新扫描 Skills 与插件扩展目录。
    pub(in crate::ui::knowledge) fn rescan_skills(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = host
                .spawn_agent(|agent| async move {
                    services::skills::rescan_extensions(&agent, Some(true), Some(true)).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    /// 弹出原生目录选择器并安装本地目录插件。
    pub(in crate::ui::knowledge) fn install_local_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let pick = pick_directory("Select Plugin Directory", cx);
        cx.spawn(async move |weak, cx| {
            if let Some(dir) = pick.await {
                let path = dir.display().to_string();
                let _ = host
                    .spawn_agent(|agent| async move {
                        services::plugins::install_plugin(&agent, &path, "local", PluginScope::User)
                            .await
                    })
                    .await;
                let _ = weak.update(cx, |this, cx| this.refresh(cx));
            }
        })
        .detach();
    }

    /// 切换 `[plugins].profile` 装配预设（`Standard` / `Pure`）并热重载插件运行时。
    pub(in crate::ui::knowledge) fn set_plugin_profile(
        &mut self,
        profile: PluginProfile,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_profile == profile {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::set_plugin_profile(&agent, profile).await?;
                    if agent.bound_session_id().is_some() {
                        let _ = services::plugins::query_plugins(&agent).await;
                    }
                    Ok::<(), zhuye_desktop_host::error::HostError>(())
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.plugin_profile = profile;
                    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                        h.0.update(cx, |s, cx| {
                            s.push_toast(
                                ToastKind::Success,
                                tr("marketplace.profileSavedToast", cx),
                                cx,
                            );
                        });
                    }
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 切换已安装插件的启用状态。
    pub(in crate::ui::knowledge) fn toggle_plugin(
        &mut self,
        id: String,
        next: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::toggle_plugin(&agent, id, next).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 按作用域卸载指定插件并刷新清单。
    pub(in crate::ui::knowledge) fn uninstall_plugin(
        &mut self,
        id: String,
        scope_s: String,
        cx: &mut Context<Self>,
    ) {
        let scope = match scope_s.as_str() {
            "project" => PluginScope::Project,
            "local" => PluginScope::Local,
            "managed" => PluginScope::Managed,
            _ => PluginScope::User,
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::uninstall_plugin(&agent, &id, scope).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 加载指定 Marketplace 仓库的插件目录。
    pub(in crate::ui::knowledge) fn browse_mkt(&mut self, name: String, cx: &mut Context<Self>) {
        self.active_mkt = Some(name.clone());
        match services::plugins::browse_marketplace(&name) {
            Ok(list) => {
                self.mkt_plugins = list;
                self.error = None;
            }
            Err(e) => self.error = Some(e.msg),
        }
        cx.notify();
    }

    /// 从当前浏览的 Marketplace 一键安装插件。
    pub(in crate::ui::knowledge) fn install_from_mkt(
        &mut self,
        mkt_name: String,
        plugin_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::install_from_marketplace(&agent, &mkt_name, &plugin_name)
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Err(e)) = res {
                    this.error = Some(e.msg);
                } else {
                    this.refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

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
