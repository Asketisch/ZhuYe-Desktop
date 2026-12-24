//! Git 工作流异步操作（状态刷新、暂存/取消暂存、提交与分支切换）。

use gpui_kit::{Context, Window};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::primitives::tr_vars;
use crate::ui::workbench::git_page::{GitPageView, GitViewTab};

impl GitPageView {
    /// 异步刷新 Git 状态、Diff 补丁、最近提交与分支列表。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let staged = self.tab == GitViewTab::Staged;
        self.loading = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let agent = host.agent.clone();
            let res = host
                .spawn(async move {
                    let st = services::git::git_status_async(&agent).await?;
                    if !st.is_repo {
                        return Ok::<_, zhuye_desktop_host::HostError>((
                            st,
                            String::new(),
                            Vec::new(),
                            Vec::new(),
                        ));
                    }
                    let diff = if staged {
                        services::git::git_diff_async(&agent, Some(true)).await?
                    } else {
                        services::git::git_unstaged_diff_async(&agent, &st.entries).await?
                    };
                    let log = services::git::git_log_async(&agent, Some(25)).await?;
                    let br = services::git::git_branches_async(&agent)
                        .await
                        .unwrap_or_default();
                    Ok::<_, zhuye_desktop_host::HostError>((st, diff, log, br))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                this.loaded_once = true;
                match res {
                    Ok(Ok((st, diff, log, br))) => {
                        this.status = Some(st);
                        this.log = log;
                        this.branches = br;
                        this.error = None;
                        this.selected.clear();
                        this.diff_viewer
                            .update(cx, |dv, cx| dv.set_patch(&diff, None, cx));
                    }
                    Ok(Err(e)) => this.error = Some(e.msg),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 对当前选中的文件集合执行 `git stage` 或 `git unstage`。
    pub(super) fn stage_or_unstage(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_empty() || self.mutating {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let paths: Vec<String> = self.selected.iter().cloned().collect();
        let unstage = self.tab == GitViewTab::Staged;
        self.mutating = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    if unstage {
                        services::git::git_unstage_async(&agent, &paths).await
                    } else {
                        services::git::git_stage_async(&agent, &paths).await
                    }
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.mutating = false;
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

    /// 使用输入栏提交信息执行 `git commit` 并推送 Toast 提示。
    pub(super) fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let msg = self.commit_input.read(cx).value().trim().to_string();
        if msg.is_empty() || self.mutating {
            return;
        }
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.mutating = true;
        cx.notify();
        self.commit_input
            .update(cx, |i, cx| i.set_value("", window, cx));
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(
                    |agent| async move { services::git::git_commit_async(&agent, &msg).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.mutating = false;
                match res {
                    Ok(Ok(short)) => {
                        if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                            h.0.update(cx, |s, cx| {
                                let msg = tr_vars("git.commitDone", &[("short", short)], cx);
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

    /// 切换到指定 Git 分支并刷新状态。
    pub(super) fn switch_branch(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.branch_menu_open = false;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::git::git_checkout_async(&agent, &branch).await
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
