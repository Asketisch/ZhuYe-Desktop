//! 模型设置的远端端点拉取模型与单模型连通性测试异步操作。

use std::collections::HashSet;

use gpui_kit::Context;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::ConfiguredModelEntry;

use crate::app::HostRuntime;
use crate::ui::primitives::tr_vars;
use crate::ui::settings::groups_section::{GroupsSectionView, ModelTestStatus};

impl GroupsSectionView {
    /// 从当前供应商端点拉取模型列表并合并进模型目录（去重保留已有自定义条目）。
    pub fn fetch_and_merge_models(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        let base = self.in_base_url.read(cx).value().trim().to_string();
        let key = self.in_api_key.read(cx).value().trim().to_string();
        let fmt = self.api_format;
        self.busy = true;
        self.error = None;
        self.notice = None;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::models::list_provider_models_for_format(&host.agent, &base, &key, fmt)
                        .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(result)) => this.merge_fetched_models(&gid, result.models, cx),
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn merge_fetched_models(
        &mut self,
        gid: &str,
        fetched: Vec<services::models::ProviderModelInfo>,
        cx: &mut Context<Self>,
    ) {
        let total = fetched.len();
        let meta = self.catalog.providers.entry(gid.to_string()).or_default();
        let mut existing: HashSet<String> = meta.models.iter().map(|m| m.id.clone()).collect();
        let mut added = 0usize;
        for info in fetched {
            if existing.insert(info.id.clone()) {
                let mut entry = ConfiguredModelEntry::from_model_id(&info.id, true);
                if info.context_window.is_some() {
                    entry.context_window = info.context_window;
                }
                if info.max_output_tokens.is_some() {
                    entry.max_output_tokens = info.max_output_tokens;
                }
                if let Some(v) = info.supports_vision {
                    entry.input.image = v;
                }
                if let Some(levels) = info.effort_levels
                    && !levels.is_empty()
                {
                    entry.effort_levels = levels;
                }
                meta.models.push(entry);
                added += 1;
            }
        }
        self.notice = Some(tr_vars(
            "settings.models.fetchedAdded",
            &[("total", total.to_string()), ("added", added.to_string())],
            cx,
        ));
        self.persist_all(true, cx);
    }

    /// 测试模型列表中的单个模型连通性，并在该行展示状态徽章。
    pub fn test_single_model(&mut self, model_id: &str, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(gid) = self.selected_id.clone() else {
            return;
        };
        let base = self.in_base_url.read(cx).value().trim().to_string();
        let key = self.in_api_key.read(cx).value().trim().to_string();
        let fmt = self.api_format;
        let model = model_id.trim().to_string();
        let status_key = (gid, model.clone());
        self.model_test_status
            .insert(status_key.clone(), ModelTestStatus::Testing);
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::models::test_provider_connection(&base, &key, fmt, &model).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                let status = match res {
                    Ok(Ok(r)) => ModelTestStatus::Ok(r.reply),
                    Ok(Err(e)) => ModelTestStatus::Err(e.msg),
                    Err(e) => ModelTestStatus::Err(e.to_string()),
                };
                this.model_test_status.insert(status_key, status);
                cx.notify();
            });
        })
        .detach();
    }
}
