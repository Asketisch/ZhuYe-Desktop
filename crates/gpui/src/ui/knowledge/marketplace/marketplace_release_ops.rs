//! 扩展中心官方插件下载加速、GGUF 模型下载、归档安装与 Marketplace 管理异步操作。

use gpui_kit::{App, Context, Window};
use tokio::sync::mpsc;
use zhuye_desktop_host::domain::download_mirrors::DownloadAccelerationOptions;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::download::DownloadProgress;
use zhuye_desktop_host::services::plugins::{
    AddMarketplaceKind, PluginInstallRequest, PluginScope,
};

use crate::app::HostRuntime;
use crate::os::dialogs::{pick_directory, pick_files};
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::knowledge::marketplace_page::MarketplacePageView;
use crate::ui::primitives::{tr, tr_vars};

impl MarketplacePageView {
    /// 读取扩展中心当前加速策略与可选自定义镜像前缀，并同步写入全局偏好。
    pub(in crate::ui::knowledge) fn current_accel_options(
        &self,
        cx: &App,
    ) -> DownloadAccelerationOptions {
        let raw = self
            .browser_mirror_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let opts = DownloadAccelerationOptions {
            mode: self.mirror_mode,
            custom_mirror: (!raw.is_empty()).then_some(raw),
        };
        if let Some(prefs) = cx.try_global::<PreferencesStore>() {
            let same = prefs.read(|d| d.download_accel == opts);
            if !same {
                prefs.set_download_accel(opts.clone());
            }
        }
        opts
    }

    pub(in crate::ui::knowledge) fn persist_download_accel(&self, cx: &App) {
        let _ = self.current_accel_options(cx);
    }

    /// 刷新官方 Release 插件清单与本地 GGUF 模型扫描结果。
    pub(in crate::ui::knowledge) fn refresh_official_plugins(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        self.release_state.loading_catalog = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    let cat =
                        services::plugins::fetch_official_plugin_catalog(&agent, &accel).await;
                    let presets = services::plugins::list_lfm_model_presets();
                    let local_models = services::plugins::probe_local_models();
                    (cat, presets, local_models)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.release_state.loading_catalog = false;
                if let Ok((cat, presets, local_models)) = res {
                    this.release_state.catalog = Some(cat);
                    this.release_state.lfm_presets = presets;
                    this.release_state.local_models = local_models;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 从官方 Release 下载、校验 SHA-256 并自动启用指定二进制插件。
    pub(in crate::ui::knowledge) fn install_official_plugin(
        &mut self,
        plugin_name: String,
        asset_name: Option<String>,
        expected_sha256: Option<String>,
        release_tag: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.release_state.downloading_plugin.is_some() {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        self.release_state.downloading_plugin = Some(plugin_name.clone());
        self.release_state.plugin_progress = None;
        self.error = None;
        cx.notify();

        let (tx, mut rx) = mpsc::unbounded_channel::<DownloadProgress>();
        let weak_prog = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            while let Some(prog) = rx.recv().await {
                if weak_prog
                    .update(cx, |this, cx| {
                        this.release_state.plugin_progress = Some(prog);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |weak, cx| {
            let req = PluginInstallRequest {
                plugin_name,
                version: None,
                release_tag,
                asset_name,
                expected_sha256,
                auto_enable: true,
                accel,
            };
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::download_and_install_release_plugin(&agent, req, Some(&tx))
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.release_state.downloading_plugin = None;
                this.release_state.plugin_progress = None;
                match res {
                    Ok(Ok(out)) => {
                        let msg = tr_vars(
                            "marketplace.officialInstalledToast",
                            &[("id", out.plugin_id), ("mirror", out.used_mirror)],
                            cx,
                        );
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| s.push_toast(ToastKind::Success, msg, cx));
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

    /// 加速下载推荐 `LFM2.5` GGUF 模型并绑定到 `[plugins.config.memory-distill].model_path`。
    pub(in crate::ui::knowledge) fn download_memory_distill_model(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.release_state.downloading_model {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        let quant = self.release_state.selected_lfm_quant.clone();
        self.release_state.downloading_model = true;
        self.release_state.model_progress = None;
        self.error = None;
        cx.notify();

        let (tx, mut rx) = mpsc::unbounded_channel::<DownloadProgress>();
        let weak_prog = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            while let Some(prog) = rx.recv().await {
                if weak_prog
                    .update(cx, |this, cx| {
                        this.release_state.model_progress = Some(prog);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::download_lfm_model_and_bind(&agent, &quant, accel, Some(&tx))
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.release_state.downloading_model = false;
                this.release_state.model_progress = None;
                match res {
                    Ok(Ok(out)) => {
                        this.release_state.last_model_outcome = Some(out);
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

    /// 弹出系统文件选择器并安装 `.tar.gz`/`.tgz`/`.zip` 插件压缩包（安装后自动启用）。
    pub(in crate::ui::knowledge) fn install_local_archive_plugin(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let pick = pick_files(false, tr("marketplace.selectPluginArchive", cx), cx);
        cx.spawn(async move |weak, cx| {
            let mut paths = pick.await;
            let Some(path) = paths.pop() else {
                return;
            };
            let res = host
                .spawn_agent(|agent| async move {
                    services::plugins::install_plugin_archive(
                        &agent,
                        &path,
                        "local",
                        PluginScope::User,
                        true,
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match res {
                    Ok(Ok(_)) => this.refresh(cx),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 为插件 `[user_config]` 的 `file` / `directory` 字段打开原生路径选择器。
    pub(in crate::ui::knowledge) fn pick_plugin_config_path(
        &mut self,
        plugin_id: String,
        key: String,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = tr("common.browse", cx);
        if is_dir {
            let pick = pick_directory(prompt, cx);
            cx.spawn_in(window, async move |weak, cx| {
                let Some(path) = pick.await else { return };
                let _ = weak.update_in(cx, |this, window, cx| {
                    if let Some(ent) = this.plugin_cfg_inputs.get(&(plugin_id, key)) {
                        let s = path.display().to_string();
                        ent.update(cx, |st, cx| st.set_value(s, window, cx));
                    }
                    cx.notify();
                });
            })
            .detach();
        } else {
            let pick = pick_files(false, prompt, cx);
            cx.spawn_in(window, async move |weak, cx| {
                let mut paths = pick.await;
                let Some(path) = paths.pop() else { return };
                let _ = weak.update_in(cx, |this, window, cx| {
                    if let Some(ent) = this.plugin_cfg_inputs.get(&(plugin_id, key)) {
                        let s = path.display().to_string();
                        ent.update(cx, |st, cx| st.set_value(s, window, cx));
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(in crate::ui::knowledge) fn pick_marketplace_dir(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pick = pick_directory(tr("common.browse", cx), cx);
        cx.spawn_in(window, async move |weak, cx| {
            let Some(dir) = pick.await else { return };
            let _ = weak.update_in(cx, |this, window, cx| {
                let path_str = dir.display().to_string();
                this.mkt_add_target
                    .update(cx, |st, cx| st.set_value(path_str, window, cx));
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui::knowledge) fn add_mkt(&mut self, cx: &mut Context<Self>) {
        let name = self.mkt_add_name.read(cx).value().trim().to_string();
        let target = self.mkt_add_target.read(cx).value().trim().to_string();
        if name.is_empty() || target.is_empty() {
            return;
        }
        let kind = self.mkt_add_kind;
        let accel = self.current_accel_options(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move {
                    services::plugins::add_marketplace(name, kind, target, None, None, accel).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(())) => this.refresh(cx),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui::knowledge) fn remove_mkt(&mut self, name: String, cx: &mut Context<Self>) {
        match services::plugins::remove_marketplace(&name) {
            Ok(()) => {
                if self.active_mkt.as_deref() == Some(name.as_str()) {
                    self.active_mkt = None;
                    self.mkt_plugins.clear();
                }
                self.refresh(cx);
            }
            Err(e) => {
                self.error = Some(e.msg);
                cx.notify();
            }
        }
    }

    pub(in crate::ui::knowledge) fn refresh_mkt(
        &mut self,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let accel = self.current_accel_options(cx);
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move {
                    services::plugins::refresh_marketplace(name.as_deref(), &accel).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(_)) => this.refresh(cx),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui::knowledge) fn discover_mkts(&mut self, cx: &mut Context<Self>) {
        self.persist_download_accel(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move {
                    services::plugins::discover_plugin_marketplaces(None, Some(20)).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(items)) => this.discovered_mkts = items,
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui::knowledge) fn connect_discovered_mkt(
        &mut self,
        repo: String,
        cx: &mut Context<Self>,
    ) {
        let suggested = repo.split('/').next_back().unwrap_or(&repo).to_string();
        let accel = self.current_accel_options(cx);
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move {
                    services::plugins::add_marketplace(
                        suggested,
                        AddMarketplaceKind::Github,
                        repo,
                        None,
                        None,
                        accel,
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(())) => this.refresh(cx),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
