//! 扩展中心宿主异步操作（刷新列表、skills.sh 检索/安装/重扫、插件启停/卸载与 Marketplace 浏览安装）。

use gpui_kit::Context;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::plugins::PluginScope;

use crate::app::HostRuntime;
use crate::os::dialogs::pick_directory;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::knowledge::marketplace_page::MarketplacePageView;

impl MarketplacePageView {
    /// 异步刷新已安装 Skills、Plugins 与本地注册的 Marketplaces。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    let sk = services::skills::list_skills(&host.agent).await;
                    let pl = services::plugins::list_plugins(&host.agent).await;
                    let mk = services::plugins::list_marketplaces(&host.agent);
                    (sk, pl, mk)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.loaded = true;
                if let Ok((sk, pl, mk)) = res {
                    match sk {
                        Ok(list) => this.skills = list,
                        Err(e) => this.error = Some(e.msg),
                    }
                    match pl {
                        Ok(list) => this.plugins = list,
                        Err(e) => this.error = Some(e.msg),
                    }
                    this.marketplaces = mk;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 检索 `skills.sh` 远程技能市场结果。
    pub(super) fn search_skills_market(&mut self, query: String, cx: &mut Context<Self>) {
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
                .tokio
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

    /// 从 GitHub 仓库或 skills.sh 市场安装技能并刷新目录。
    pub(super) fn install_skill(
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
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    if from_market {
                        services::skills::install_skill_from_market(&host.agent, &source).await
                    } else {
                        services::skills::install_skill(&host.agent, &source).await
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
                            crate::stores::reducer::push_toast(
                                &mut s.state,
                                ToastKind::Success,
                                "Skill installed".to_string(),
                            );
                            cx.notify();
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
    pub(super) fn rescan_skills(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = host
                .tokio
                .spawn(async move {
                    services::skills::rescan_extensions(&host.agent, Some(true), Some(true)).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| this.refresh(cx));
        })
        .detach();
    }

    /// 弹出原生目录选择器并安装本地目录插件。
    pub(super) fn install_local_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let pick = pick_directory("Select Plugin Directory", cx);
        cx.spawn(async move |weak, cx| {
            if let Some(dir) = pick.await {
                let path = dir.display().to_string();
                let _ = host
                    .tokio
                    .spawn(async move {
                        services::plugins::install_plugin(
                            &host.agent,
                            &path,
                            "local",
                            PluginScope::User,
                        )
                        .await
                    })
                    .await;
                let _ = weak.update(cx, |this, cx| this.refresh(cx));
            }
        })
        .detach();
    }

    /// 切换已安装插件的启用状态。
    pub(super) fn toggle_plugin(&mut self, id: String, next: bool, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move { services::plugins::toggle_plugin(&host.agent, id, next).await })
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
    pub(super) fn uninstall_plugin(&mut self, id: String, scope_s: String, cx: &mut Context<Self>) {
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
            let res =
                host.tokio
                    .spawn(async move {
                        services::plugins::uninstall_plugin(&host.agent, &id, scope).await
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
    pub(super) fn browse_mkt(&mut self, name: String, cx: &mut Context<Self>) {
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
    pub(super) fn install_from_mkt(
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
                .tokio
                .spawn(async move {
                    services::plugins::install_from_marketplace(
                        &host.agent,
                        &mkt_name,
                        &plugin_name,
                    )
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
}
