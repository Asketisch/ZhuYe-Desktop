//! 系统设置主视图与宿主机之间的异步配置加载、提交、用户指令写入与更新检查控制器。

use gpui_kit::{Context, Window};
use zhuye_config::ZhuyeConfig;
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::primitives::{tr, tr_vars};
use crate::ui::settings::sections::serialize_and_validate_cfg;
use crate::ui::settings::view::SettingsView;

impl SettingsView {
    /// 从宿主机重新拉取脱敏配置文本、用户指令与运行状态。
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.loaded = true;
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        // 内存模型必须持有真实配置快照，避免修改无关设置时将 `<redacted>` 写回磁盘；
        // 高级 TOML 编辑器仅展示脱敏文本。
        self.state.cfg = host.agent.cfg_snapshot();
        let redacted_raw = services::config::get_config(&host.agent).unwrap_or_default();
        self.state.raw_toml_editor.update(cx, |ed, cx| {
            ed.set_document("config.toml", &redacted_raw, window, cx)
        });
        let inst = services::config::get_user_instructions().unwrap_or_default();
        self.state
            .instructions
            .update(cx, |ta, cx| ta.set_value(inst, window, cx));
        self.state.cfg_info = Some(services::runtime_status::config_info(&host.agent));
        self.state.pool_status = services::runtime_status::credential_pool_status(&host.agent);
        self.groups
            .update(cx, |g, cx| g.reload_from_host(window, cx));
        cx.notify();
    }

    pub(super) fn commit_cfg(
        &mut self,
        cfg: ZhuyeConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let raw = match serialize_and_validate_cfg(&cfg) {
            Ok(s) => s,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        let redacted_raw =
            toml::to_string_pretty(&services::config::redact_config(&cfg)).unwrap_or_default();
        self.state.cfg = cfg;
        self.state.raw_toml_editor.update(cx, |ed, cx| {
            ed.set_document("config.toml", &redacted_raw, window, cx)
        });
        self.save_raw_toml(host, raw, window.window_handle(), true, cx);
    }

    pub(super) fn save_raw_toml(
        &mut self,
        host: HostRuntime,
        raw: String,
        win_handle: gpui_kit::AnyWindowHandle,
        rollback_editor: bool,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        let host_for_rollback = host.clone();
        let saved_new_prompt = cx
            .try_global::<crate::stores::PreferencesStore>()
            .and_then(|prefs| crate::stores::policy::read_prompt_selection(prefs, None));
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    if let Some(sel) = saved_new_prompt.as_ref() {
                        services::prompts::sync_unbound_prompt_selection(&agent, sel);
                    }
                    services::config::save_config(&agent, &raw).await
                })
                .await;
            let rollback_doc = weak
                .update(cx, |this, cx| {
                    let out = match res {
                        Ok(Ok(_)) => {
                            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                                h.0.update(cx, |s, cx| {
                                    let msg = tr("common.saved", cx);
                                    s.push_toast(ToastKind::Success, msg, cx);
                                });
                            }
                            crate::ui::nav::NavController::notify_model_config_changed(cx);
                            crate::ui::nav::ShellActions::sync_active_plugins(cx);
                            None
                        }
                        Ok(Err(e)) => {
                            // 修复原因/依据：仅当调用方（commit_cfg）曾乐观覆盖编辑器时才回滚文档；
                            // 高级 TOML 手工编辑失败时必须保留用户输入以便就地修正。
                            let prev_cfg = host_for_rollback.agent.cfg_snapshot();
                            let prev_raw = rollback_editor.then(|| {
                                toml::to_string_pretty(&services::config::redact_config(&prev_cfg))
                                    .unwrap_or_default()
                            });
                            this.state.cfg = prev_cfg;
                            this.error = Some(e.msg);
                            prev_raw.map(|r| (this.state.raw_toml_editor.clone(), r))
                        }
                        // 修复原因/依据：任务 panic 或被取消时会返回 Err(JoinError)，
                        // 不得落入“已保存”分支发出误导性成功提示，同时按需回滚乐观配置快照。
                        Err(join_err) => {
                            let prev_cfg = host_for_rollback.agent.cfg_snapshot();
                            let prev_raw = rollback_editor.then(|| {
                                toml::to_string_pretty(&services::config::redact_config(&prev_cfg))
                                    .unwrap_or_default()
                            });
                            this.state.cfg = prev_cfg;
                            this.error = Some(tr_vars(
                                "toast.saveFailed",
                                &[("msg", join_err.to_string())],
                                cx,
                            ));
                            prev_raw.map(|r| (this.state.raw_toml_editor.clone(), r))
                        }
                    };
                    cx.notify();
                    out
                })
                .ok()
                .flatten();
            if let Some((editor, prev_raw)) = rollback_doc {
                let _ = win_handle.update(cx, |_, window, cx| {
                    editor.update(cx, |ed, cx| {
                        ed.set_document("config.toml", &prev_raw, window, cx)
                    });
                });
            }
        })
        .detach();
    }

    pub(super) fn save_user_instructions(&mut self, cx: &mut Context<Self>) {
        let txt = self.state.instructions.read(cx).value().to_string();
        if let Err(e) = services::config::save_user_instructions(&txt) {
            self.error = Some(e.msg);
        } else {
            self.error = None;
            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                h.0.update(cx, |s, cx| {
                    let msg = tr("common.saved", cx);
                    s.push_toast(ToastKind::Success, msg, cx);
                });
            }
        }
        cx.notify();
    }

    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn(async move {
                    services::maintenance::check_update(env!("CARGO_PKG_VERSION")).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(info) = res {
                    this.state.update_info = Some(info);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
