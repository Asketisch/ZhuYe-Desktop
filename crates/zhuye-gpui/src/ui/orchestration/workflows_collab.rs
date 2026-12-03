//! 多 Agent Discussion 协作与 DAG Pipeline 编排面板。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;

use super::workflows_tab::WorkflowsTabState;
use crate::app::HostRuntime;
use crate::os::dialogs::pick_files;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, pill_btn, tr, tr_vars};

impl WorkflowsTabState {
    fn pick_discussion_config(&self, cx: &mut Context<Self>) {
        let title = tr("workflows.pickDiscussion", cx);
        let task = pick_files(false, &title, cx);
        cx.spawn(async move |weak, cx| {
            if let Some(path) = task.await.into_iter().next() {
                let _ = weak.update(cx, |this, cx| {
                    this.discussion_path = Some(path);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn run_discussion(&mut self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let Some(path) = self.discussion_path.clone() else {
            ToastDispatch::warn(cx, "请先选择讨论配置文件");
            return;
        };
        self.discussion_running = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let res =
                host.tokio
                    .spawn(async move {
                        services::orchestration::run_discussion(&host.agent, &path).await
                    })
                    .await;
            let _ = weak.update(cx, |this, cx| {
                this.discussion_running = false;
                match res {
                    Ok(Ok(out)) => {
                        this.last_report = Some(out.transcript);
                        this.refresh(cx);
                    }
                    Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_pipeline(&self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = self.pipe_name_in.read(cx).value().trim().to_string();
        let toml = self.pipe_toml_in.read(cx).value().to_string();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::orchestration::save_pipeline_config(&host.agent, &name, &toml).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(saved)) => {
                    let msg = tr_vars("workflows.pipelineSavedToast", &[("name", saved.name)], cx);
                    ToastDispatch::info(cx, msg);
                    this.refresh(cx);
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    fn run_pipeline(&self, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = self.pipe_name_in.read(cx).value().trim().to_string();
        let topic = self.pipe_topic_in.read(cx).value().trim().to_string();
        let path_opt = self
            .pipelines
            .iter()
            .find(|p| p.name == name)
            .map(|p| PathBuf::from(&p.path));
        let Some(path) = path_opt else {
            ToastDispatch::warn(cx, "请先保存或选择一个 Pipeline 配置");
            return;
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::orchestration::run_pipeline(
                        &host.agent,
                        &path,
                        &topic,
                        None,
                        HashMap::new(),
                    )
                    .await
                })
                .await;
            let _ = weak.update(cx, |this, cx| match res {
                Ok(Ok(rep)) => {
                    this.last_report = Some(format!(
                        "Pipeline '{}' [{}] · {} nodes · {}ms",
                        rep.topic,
                        rep.status,
                        rep.nodes.len(),
                        rep.total_elapsed_ms
                    ));
                    cx.notify();
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    /// 渲染多 Agent Discussion 与 DAG Pipeline 编排子视图。
    pub(super) fn render_workflows(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(self.render_discussion_section(t, cx))
            .child(self.render_pipeline_section(t, cx))
            .when_some(self.last_report.clone(), |d, rep| {
                d.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface_2)
                        .text_size(px(t.fs_xs))
                        .text_color(t.fg_2)
                        .child(rep),
                )
            })
    }

    fn render_discussion_section(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let path_str = self
            .discussion_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| tr("collaboration.discussionNoConfig", cx));
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(t.fg)
                    .child(tr("collaboration.discussionTitle", cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(path_str),
                    )
                    .child(
                        pill_btn(
                            "disc-pick",
                            tr("collaboration.discussionPickConfig", cx),
                            false,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.pick_discussion_config(cx))),
                    )
                    .child(
                        pill_btn("disc-run", tr("collaboration.discussionRun", cx), true, t)
                            .on_click(cx.listener(|this, _, _, cx| this.run_discussion(cx))),
                    )
                    .when(self.discussion_running, |row| {
                        row.child(
                            pill_btn("disc-cancel", tr("common.cancel", cx), false, t).on_click(
                                cx.listener(|_, _, _, cx| {
                                    if let Some(host) = cx.try_global::<HostRuntime>() {
                                        let _ = services::orchestration::cancel_discussions(
                                            &host.agent,
                                        );
                                    }
                                }),
                            ),
                        )
                    }),
            )
            .children(self.discussions.iter().take(5).map(|d| {
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(format!(
                        "{} · {} ({} msgs)",
                        d.session_id,
                        d.title.clone().unwrap_or_else(|| "—".into()),
                        d.message_count
                    ))
            }))
    }

    fn render_pipeline_section(&self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(t.fs_sm))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(t.fg)
                    .child(tr("workflows.dagPipeline", cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(self.pipelines.iter().map(|p| {
                        let pc = p.clone();
                        pill_btn(
                            gpui_kit::SharedString::from(format!("pipe-cfg-{}", p.name)),
                            p.name.clone(),
                            false,
                            t,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.pipe_name_in
                                    .update(cx, |s, cx| s.set_value(pc.name.clone(), window, cx));
                                this.pipe_toml_in
                                    .update(cx, |s, cx| s.set_value(pc.toml.clone(), window, cx));
                                cx.notify();
                            },
                        ))
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.0))
                    .child(div().w(px(180.0)).child(Input::new(&self.pipe_name_in)))
                    .child(div().flex_1().child(Input::new(&self.pipe_topic_in))),
            )
            .child(Textarea::new(&self.pipe_toml_in))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.0))
                    .child(
                        pill_btn("pipe-validate", tr("workflows.validateSave", cx), false, t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_pipeline(cx))),
                    )
                    .child(
                        pill_btn("pipe-run-cfg", tr("workflows.runConfig", cx), true, t)
                            .on_click(cx.listener(|this, _, _, cx| this.run_pipeline(cx))),
                    ),
            )
    }
}
