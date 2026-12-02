//! 侧栏会话生命周期异步操作（重命名 / Fork / 归档 / 删除 / 导出 Markdown）。

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Window};
use zhuye_desktop_host::services;
use zhuye_protocol::ThreadId;

use crate::app::HostRuntime;
use crate::stores::AgentStoreHandle;
use crate::stores::types::ToastKind;
use crate::ui::harness::sidebar::SidebarView;
use crate::ui::nav::{NavController, NavHandle};
use crate::ui::primitives::{tr, tr_vars};

impl SidebarView {
    pub(crate) fn begin_rename(
        &mut self,
        scope_key: String,
        session_id: String,
        current_title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu_session_key = None;
        self.rename_session_key = Some(scope_key);
        let rename_ph = tr("sidebar.renamePrompt", cx);
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current_title)
                .placeholder(rename_ph)
        });
        input.update(cx, |st, cx| st.focus(window, cx));
        cx.subscribe(&input, move |this, ent, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let next_name = ent.read(cx).value().to_string();
                this.commit_rename(session_id.clone(), next_name, cx);
            }
        })
        .detach();
        self.rename_input = Some(input);
        cx.notify();
    }

    pub(crate) fn commit_rename(
        &mut self,
        session_id: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.rename_session_key = None;
        self.rename_input = None;
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            cx.notify();
            return;
        }
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::sessions::rename_session(&agent, tid, &trimmed).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Ok(())) = res {
                    this.refresh_sessions(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn fork_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let res = host
                .tokio
                .spawn(
                    async move { services::sessions::fork_session(&agent, tid, None, None).await },
                )
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Ok(Ok(child)) = res {
                    NavController::open_session(child, cx);
                    this.refresh_sessions(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn archive_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let _ = host
                .tokio
                .spawn(async move { services::sessions::archive_session(&agent, tid).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(nav) = cx.try_global::<NavHandle>().cloned()
                    && nav.0.read(cx).active_session_id.as_deref() == Some(session_id.as_str())
                {
                    NavController::go_home(cx);
                }
                this.refresh_sessions(cx);
            });
        })
        .detach();
    }

    pub(crate) fn delete_session(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let agent = host.agent.clone();
        cx.spawn(async move |weak, cx| {
            let _ = host
                .tokio
                .spawn(async move { services::sessions::delete_session(&agent, tid).await })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(nav) = cx.try_global::<NavHandle>().cloned()
                    && nav.0.read(cx).active_session_id.as_deref() == Some(session_id.as_str())
                {
                    NavController::go_home(cx);
                }
                this.refresh_sessions(cx);
            });
        })
        .detach();
    }

    pub(crate) fn export_markdown(&mut self, session_id: String, cx: &mut Context<Self>) {
        self.menu_session_key = None;
        let Ok(tid) = ThreadId::parse_str(&session_id) else {
            return;
        };
        let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
            return;
        };
        let store_h = cx.try_global::<AgentStoreHandle>().cloned();
        cx.spawn(async move |_, cx| {
            let res = host
                .tokio
                .spawn(async move { services::export::export_session_markdown(tid).await })
                .await;
            if let Some(h) = store_h {
                h.0.update(cx, |store, cx| {
                    let msg = match res {
                        Ok(Ok(out)) => tr_vars("sidebar.exportOk", &[("path", out.path)], cx),
                        Ok(Err(e)) => tr_vars("sidebar.exportErr", &[("err", e.msg)], cx),
                        Err(e) => tr_vars("sidebar.exportErr", &[("err", e.to_string())], cx),
                    };
                    crate::stores::reducer::push_toast(&mut store.state, ToastKind::Info, msg);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
