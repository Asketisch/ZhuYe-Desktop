//! 多账号凭据池动作：切换优先账号、删除凭据与异步查询单账号配额。

use gpui_kit::{Context, Window};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::config::PlanQuotaSnapshot;

use crate::app::HostRuntime;
use crate::ui::settings::groups_section::GroupsSectionView;

/// 单条凭据在界面中的配额查询状态。
#[derive(Clone, Debug)]
pub enum CredentialQuotaState {
    Loading,
    Ready(PlanQuotaSnapshot),
    Err(String),
}

impl GroupsSectionView {
    pub(crate) fn set_preferred_account(
        &mut self,
        group_id: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let gid = group_id.to_string();
        let lbl = label.to_string();
        cx.spawn_in(window, async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::auth::set_preferred_credential(&agent, &gid, &lbl).await
                })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| match res {
                Ok(Ok(())) => this.reload_from_host(window, cx),
                Ok(Err(e)) => {
                    this.error = Some(e.msg);
                    cx.notify();
                }
                Err(e) => {
                    this.error = Some(e.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn delete_credential_account(
        &mut self,
        group_id: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let gid = group_id.to_string();
        let lbl = label.to_string();
        cx.spawn_in(window, async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::auth::remove_group_credential(&agent, &gid, &lbl).await
                })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| match res {
                Ok(Ok(())) => this.reload_from_host(window, cx),
                Ok(Err(e)) => {
                    this.error = Some(e.msg);
                    cx.notify();
                }
                Err(e) => {
                    this.error = Some(e.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn check_credential_quota(
        &mut self,
        group_id: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let key = (group_id.to_string(), label.to_string());
        self.cred_quotas
            .insert(key.clone(), CredentialQuotaState::Loading);
        cx.notify();

        let gid = group_id.to_string();
        let lbl = label.to_string();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::models::query_group_credential_quota(&agent, &gid, &lbl).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                let next = match res {
                    Ok(Ok(snap)) => CredentialQuotaState::Ready(snap),
                    Ok(Err(e)) => CredentialQuotaState::Err(e.msg),
                    Err(e) => CredentialQuotaState::Err(e.to_string()),
                };
                this.cred_quotas.insert(key, next);
                cx.notify();
            });
        })
        .detach();
    }
}
