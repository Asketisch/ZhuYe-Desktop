//! Agent 定义 CRUD、活跃 Agent 切换与定义列表渲染。

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::{
    Context, ParentElement as _, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::agents::{ActiveAgentInfo, AgentDefinition};

use super::agents_tab::AgentsTabState;
use crate::app::HostRuntime;
use crate::theme::tokens::{RADIUS_MD, ZhuyeTheme};
use crate::ui::primitives::{ToastDispatch, badge_pill, icon_btn, pill_btn, tr, tr_vars};

impl AgentsTabState {
    fn begin_edit_def(
        &mut self,
        def: Option<&AgentDefinition>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_is_new = def.is_none();
        self.editing_open = true;
        let name = def.map(|d| d.name.clone()).unwrap_or_default();
        let desc = def.map(|d| d.description.clone()).unwrap_or_default();
        let model = def.and_then(|d| d.model.clone()).unwrap_or_default();
        let prompt = def.map(|d| d.system_prompt.clone()).unwrap_or_default();
        self.spawnable = def.is_none_or(|d| d.spawnable);
        self.readonly = def.is_some_and(|d| d.readonly);
        self.name_in
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.desc_in
            .update(cx, |s, cx| s.set_value(desc, window, cx));
        self.model_in
            .update(cx, |s, cx| s.set_value(model, window, cx));
        self.prompt_in
            .update(cx, |s, cx| s.set_value(prompt, window, cx));
        cx.notify();
    }

    fn save_def(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<HostRuntime>().is_none() {
            return;
        }
        let name = self.name_in.read(cx).value().trim().to_string();
        let desc = self.desc_in.read(cx).value().trim().to_string();
        let model_raw = self.model_in.read(cx).value().trim().to_string();
        let prompt = self.prompt_in.read(cx).value().to_string();
        let def = AgentDefinition {
            name,
            description: desc,
            spawnable: self.spawnable,
            readonly: self.readonly,
            model: (!model_raw.is_empty()).then_some(model_raw),
            system_prompt: prompt,
            ..Default::default()
        };
        let create_only = self.editing_is_new;
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { services::agents::save_agent_def(def, create_only) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(_) => {
                        this.editing_open = false;
                        ToastDispatch::info(cx, "Agent 定义已保存");
                        this.refresh(cx);
                    }
                    Err(e) => ToastDispatch::error(cx, e.msg),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn activate(&mut self, name: String, cx: &mut Context<Self>) {
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let res = host
                .spawn_agent(|agent| async move {
                    services::agents::set_active_agent(&agent, &name).await
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match res {
                    Ok(Ok(info)) => {
                        this.active_agent = Some(info);
                        ToastDispatch::info(cx, "已切换活跃 Agent 并重绑会话");
                    }
                    Ok(Err(e)) => ToastDispatch::error(cx, e.msg),
                    Err(e) => ToastDispatch::error(cx, e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_def(&mut self, name: String, cx: &mut Context<Self>) {
        self.busy = true;
        cx.spawn(async move |weak, cx| {
            let _ = services::agents::delete_agent_def(&name);
            let _ = weak.update(cx, |this, cx| {
                this.busy = false;
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// 渲染「Agent 定义」子分页。
    pub(super) fn render_defs_tab(
        &mut self,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let active_name = self
            .active_agent
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when_some(self.active_agent.clone(), |this, active| {
                this.child(self.render_active_banner(active, t, cx))
            })
            .when(self.editing_open, |this| {
                this.child(self.render_def_editor(t, cx))
            })
            .children(
                self.defs
                    .iter()
                    .map(|def| self.render_def_card(def, &active_name, t, cx)),
            )
    }

    fn render_active_banner(
        &self,
        active: ActiveAgentInfo,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.line)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(format!(
                                        "{}: {}",
                                        tr("agents.active.current", cx),
                                        active.name
                                    )),
                            )
                            .when(!active.def_found, |row| {
                                row.child(badge_pill(
                                    tr("agents.active.builtin", cx),
                                    t.fill,
                                    t.fg_3,
                                    t,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(format!(
                                "{}: {} · 预算 {} 字符",
                                tr("agents.active.memoryScopes", cx),
                                if active.memory_scopes.is_empty() {
                                    tr("agents.active.noMemoryScopes", cx)
                                } else {
                                    active.memory_scopes.join(", ")
                                },
                                active.inject_budget_chars
                            )),
                    ),
            )
            .child(
                pill_btn("agents-add", tr("agents.new", cx), true, t).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.begin_edit_def(None, window, cx);
                    },
                )),
            )
    }

    fn render_def_editor(&mut self, t: &ZhuyeTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        div()
            .p(px(12.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(t.accent_line)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(Input::new(&self.name_in).disabled(!self.editing_is_new))
            .child(Input::new(&self.desc_in))
            .child(Input::new(&self.model_in))
            .child(Textarea::new(&self.prompt_in))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        pill_btn(
                            "agent-toggle-spawn",
                            tr_vars(
                                "agents.spawnableVal",
                                &[("val", self.spawnable.to_string())],
                                cx,
                            ),
                            self.spawnable,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.spawnable = !this.spawnable;
                            cx.notify();
                        })),
                    )
                    .child(
                        pill_btn(
                            "agent-toggle-ro",
                            tr_vars(
                                "agents.readonlyVal",
                                &[("val", self.readonly.to_string())],
                                cx,
                            ),
                            self.readonly,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.readonly = !this.readonly;
                            cx.notify();
                        })),
                    )
                    .child(div().flex_1())
                    .child(
                        pill_btn("agent-edit-cancel", tr("common.cancel", cx), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.editing_open = false;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        pill_btn("agent-edit-save", tr("common.save", cx), true, t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_def(cx))),
                    ),
            )
    }

    fn render_def_card(
        &self,
        def: &AgentDefinition,
        active_name: &str,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let is_active = def.name == active_name;
        let def_edit = def.clone();
        let name_act = def.name.clone();
        let name_del = def.name.clone();
        div()
            .p(px(10.0))
            .rounded(px(RADIUS_MD))
            .bg(t.surface)
            .border_1()
            .border_color(if is_active { t.accent_line } else { t.line })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(t.fs_sm))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(t.fg)
                                    .child(def.name.clone()),
                            )
                            .when_some(def.model.clone(), |row, m| {
                                row.child(badge_pill(m, t.fill, t.fg_3, t))
                            })
                            .when(def.readonly, |row| {
                                row.child(badge_pill(
                                    tr("agents.readonly", cx),
                                    t.warn_bg,
                                    t.warn,
                                    t,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(t.fs_xs))
                            .text_color(t.fg_3)
                            .child(def.description.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(!is_active, |row| {
                        row.child(
                            pill_btn(
                                gpui_kit::SharedString::from(format!("act-{}", def.name)),
                                tr("agents.setActiveShort", cx),
                                true,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.activate(name_act.clone(), cx),
                            )),
                        )
                    })
                    .child(
                        pill_btn(
                            gpui_kit::SharedString::from(format!("edt-{}", def.name)),
                            "编辑",
                            false,
                            t,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.begin_edit_def(Some(&def_edit), window, cx)
                            },
                        )),
                    )
                    .child(
                        icon_btn(
                            gpui_kit::SharedString::from(format!("del-{}", def.name)),
                            IconName::Delete,
                            false,
                            t,
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.delete_def(name_del.clone(), cx)
                            }),
                        ),
                    ),
            )
    }
}
