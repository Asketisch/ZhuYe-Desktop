//! Squad 小队创建、选择、Leader 任务委派与删除管理面板。

use gpui_kit::component::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::orchestration::{Actor, SquadSpec};

use super::tasks_tab::TasksTabState;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, icon_btn, pill_btn, tr, tr_vars};

impl TasksTabState {
    fn create_squad(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let name = self.squad_name_in.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.squad_name_in
            .update(cx, |s, cx| s.set_value("", window, cx));
        let spec = SquadSpec {
            name: name.clone(),
            description: None,
            leader_actor: Actor::from_agent_id(&format!("team-lead@{name}")),
            members: Vec::new(),
            created_at_ms: 0,
        };
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::orchestration::create_squad(&host.agent, spec).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Err(e)) = res {
                    ToastDispatch::error(cx, e.msg);
                } else {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn delegate_squad_next(&self, name: String, leader: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |_, cx| {
            let res = host
                .tokio
                .spawn(async move {
                    services::orchestration::delegate_next(&host.agent, &name, &leader).await
                })
                .await;
            cx.update(|cx| match res {
                Ok(Ok(Some(t))) => {
                    let msg = tr_vars(
                        "tasks.delegatedToast",
                        &[("id", t.id.to_string()), ("subject", t.subject)],
                        cx,
                    );
                    ToastDispatch::info(cx, msg);
                }
                Ok(Ok(None)) => {
                    let msg = tr("tasks.noDelegatableToast", cx);
                    ToastDispatch::info(cx, msg);
                }
                Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                Err(e) => ToastDispatch::error(cx, e.to_string()),
            });
        })
        .detach();
    }

    fn delete_squad(&self, name: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let _ = host
                .tokio
                .spawn(
                    async move { services::orchestration::delete_squad(&host.agent, &name).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.selected_squad = None;
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// 渲染 Squad 小队视图。
    pub(super) fn render_squad(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let selected = self
            .selected_squad
            .as_ref()
            .and_then(|name| self.squads.iter().find(|s| &s.name == name))
            .cloned();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.line)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(Input::new(&self.squad_name_in)))
                    .child(
                        pill_btn("squad-create", tr("squad.create", cx), true, t).on_click(
                            cx.listener(|this, _, window, cx| this.create_squad(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(self.squads.iter().map(|sq| {
                        let active = self.selected_squad.as_deref() == Some(sq.name.as_str());
                        let nm = sq.name.clone();
                        pill_btn(
                            gpui_kit::SharedString::from(format!("sq-sel-{}", sq.name)),
                            format!("{} ({})", sq.name, sq.members.len()),
                            active,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_squad = Some(nm.clone());
                            cx.notify();
                        }))
                    })),
            )
            .when_some(selected, |d, sq| {
                let name_del = sq.name.clone();
                let name_dlg = sq.name.clone();
                let leader = sq.leader_actor.actor_id.clone();
                d.child(
                    div()
                        .p(px(12.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.surface)
                        .border_1()
                        .border_color(t.line)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(sq.name),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.fs_xs))
                                        .text_color(t.fg_3)
                                        .child(format!(
                                            "{} · {}",
                                            tr_vars(
                                                "squad.leaderBadge",
                                                &[("id", leader.clone())],
                                                cx,
                                            ),
                                            tr_vars(
                                                "squad.memberCount",
                                                &[
                                                    ("count", sq.members.len().to_string()),
                                                    (
                                                        "plural",
                                                        if sq.members.len() == 1 {
                                                            String::new()
                                                        } else {
                                                            "s".to_string()
                                                        },
                                                    ),
                                                ],
                                                cx,
                                            ),
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .child(
                                    pill_btn("sq-delegate", tr("squad.delegateNext", cx), true, t)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delegate_squad_next(
                                                name_dlg.clone(),
                                                leader.clone(),
                                                cx,
                                            )
                                        })),
                                )
                                .child(icon_btn("sq-del", IconName::Delete, false, t).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.delete_squad(name_del.clone(), cx)
                                    }),
                                )),
                        ),
                )
            })
    }
}
