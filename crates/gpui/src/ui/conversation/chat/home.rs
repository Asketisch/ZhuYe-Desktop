//! 对话英雄态主页视图（烛夜动态徽记 + 问候语 + 当前工作区指示）。

use chrono::Timelike as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::ui::nav::{ChatViewMode, NavController, NavHandle, NavRoute};
use crate::ui::primitives::{theme, tr};
use crate::widgets::emblem::ZhuyeEmblemView;

/// 居中英雄态渲染视图（在 `turns.is_empty()` 时显示于输入框上方）。
pub struct HomeHeroView {
    pub(crate) emblem: Entity<ZhuyeEmblemView>,
    last_hero_key: (bool, Option<String>),
}

impl HomeHeroView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let emblem = cx.new(|cx| ZhuyeEmblemView::new(px(230.0), false, cx));
        let nav = NavController::entity(cx);
        let initial_key = Self::read_hero_key(cx);
        emblem.update(cx, |e, cx| {
            e.set_paused(!initial_key.0, cx);
        });
        cx.observe(&nav, |this, _, cx| this.sync_hero_state(cx))
            .detach();
        cx.observe_global::<crate::i18n::I18nState>(|_, cx| cx.notify())
            .detach();
        if let Some(agent_store) = cx.try_global::<AgentStoreHandle>().map(|h| h.0.clone()) {
            cx.observe(&agent_store, |this, _, cx| this.sync_hero_state(cx))
                .detach();
        }
        if let Some(shell_ui) = cx.try_global::<ShellUiHandle>().map(|h| h.0.clone()) {
            cx.observe(&shell_ui, |this, _, cx| this.sync_hero_state(cx))
                .detach();
        }
        Self {
            emblem,
            last_hero_key: initial_key,
        }
    }

    /// 判定当前是否处于可见的首页/空白新建会话英雄态，并采集工作区标识用于变更刷新。
    fn read_hero_key(cx: &App) -> (bool, Option<String>) {
        let turns_empty = cx
            .try_global::<AgentStoreHandle>()
            .is_none_or(|h| h.0.read(cx).state().turns().is_empty());
        let nav_hero = cx.try_global::<NavHandle>().is_none_or(|h| {
            let nav = h.0.read(cx);
            matches!(nav.route, NavRoute::Home | NavRoute::Chat)
                && nav.active_sub_session.is_none()
                && nav.view_mode == ChatViewMode::Chat
        });
        let shell_clear = cx.try_global::<ShellUiHandle>().is_none_or(|h| {
            let sh = h.0.read(cx);
            !sh.settings_open && !(sh.full_view_tab_id.is_some() && sh.dock_open)
        });
        let ws = crate::ui::workspace_tokens::active_workspace_path(cx);
        (turns_empty && nav_hero && shell_clear, ws)
    }

    fn sync_hero_state(&mut self, cx: &mut Context<Self>) {
        let next = Self::read_hero_key(cx);
        if next != self.last_hero_key {
            self.last_hero_key = next.clone();
            self.emblem.update(cx, |e, cx| e.set_paused(!next.0, cx));
            cx.notify();
        }
    }

    fn greeting(cx: &App) -> String {
        let hour = chrono::Local::now().hour();
        if hour < 12 {
            tr("home.greeting.morning", cx)
        } else if hour < 18 {
            tr("home.greeting.afternoon", cx)
        } else {
            tr("home.greeting.evening", cx)
        }
    }
}

impl Render for HomeHeroView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let active_ws = crate::ui::workspace_tokens::active_workspace_path(cx);
        let ws_short =
            crate::ui::workspace_tokens::active_workspace_label(cx, "composer.top.noWorkspace");
        let has_ws = active_ws.is_some();

        div()
            .id("zhuye-home-hero")
            .debug_selector(|| "zhuye-home-hero".into())
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .px(px(20.0))
            .py(px(20.0))
            .child(self.emblem.clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(t.fs_2xl))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(t.fg)
                            .child(Self::greeting(cx)),
                    )
                    .when(!ws_short.is_empty(), |this| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(t.fs_sm))
                                .text_color(if has_ws { t.fg_3 } else { t.fg_4 })
                                .child(
                                    if crate::ui::workspace_tokens::is_active_workspace_remote(cx) {
                                        Icon::new(gpui_kit::assets::IconName::Server)
                                    } else {
                                        Icon::new(IconName::Folder)
                                    }
                                    .size(px(13.0))
                                    .text_color(if has_ws { t.accent } else { t.fg_4 }),
                                )
                                .child(ws_short),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::{TestAppContext, VisualTestContext};
    use zhuye_protocol::event_msg::{EventMsg, TurnStartedEvent};
    use zhuye_protocol::{Event, TurnId};

    use crate::app::HostRuntime;
    use crate::stores::{AgentStoreHandle, ShellUiHandle};
    use crate::ui::nav::{ChatViewMode, NavController, NavHandle, NavRoute};
    use crate::ui::tests::boot_ui_harness;

    fn settle_and_draw(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }

    fn drive_workspace_transition(vcx: &mut VisualTestContext, rt: &HostRuntime) {
        for _ in 0..8 {
            rt.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            settle_and_draw(vcx);
        }
    }

    fn assert_emblem_running_and_ticking(
        vcx: &mut VisualTestContext,
        emblem: &gpui_kit::Entity<crate::widgets::emblem::ZhuyeEmblemView>,
        scene: &str,
    ) {
        settle_and_draw(vcx);
        let (paused, has_frame, ptr0, img0) = vcx.read(|cx| {
            let v = emblem.read(cx);
            (
                v.is_paused(),
                v.has_frame(),
                v.current_frame_ptr(),
                v.current_frame_image(),
            )
        });
        assert!(!paused, "{scene}: 雄鸡徽记不应被暂停");
        assert!(has_frame, "{scene}: 雄鸡徽记应生成可见帧");
        let img0 = img0.expect("frame image");
        let in_atlas = vcx.update(|window, _| window.has_image_atlas_entry(&img0));
        assert!(in_atlas, "{scene}: 雄鸡徽记帧应真实绘制进窗口图集");

        vcx.executor().advance_clock(Duration::from_millis(30));
        settle_and_draw(vcx);
        let ptr1 = vcx.read(|cx| emblem.read(cx).current_frame_ptr());
        assert_ne!(ptr0, ptr1, "{scene}: 推进时钟后应持续播放下一帧动效");
    }

    #[gpui_kit::test]
    async fn home_hero_emblem_renders_and_animates_across_workspaces_and_new_sessions(
        cx: &mut TestAppContext,
    ) {
        let shell = boot_ui_harness(cx);
        let win = cx.windows()[0];
        let mut vcx = VisualTestContext::from_window(win, cx);
        let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
        let emblem = vcx.read(|cx| shell.read(cx).chat.read(cx).hero.read(cx).emblem.clone());

        // 1. 冷启动默认 NavRoute::Home（无工作区）
        vcx.read(|cx| {
            assert_eq!(cx.global::<NavHandle>().0.read(cx).route, NavRoute::Home);
        });
        assert_emblem_running_and_ticking(&mut vcx, &emblem, "冷启动首页");

        // 2. 打开本地目录 A 新建会话
        let ws_a = tempfile::tempdir().expect("ws_a");
        let ws_a_str = ws_a.path().display().to_string();
        vcx.update(|_, cx| NavController::open_workspace_new_chat(ws_a_str, Some(true), cx));
        drive_workspace_transition(&mut vcx, &rt);
        assert_emblem_running_and_ticking(&mut vcx, &emblem, "打开目录 A 新会话");

        // 3. 切换目录 B 与清除工作区新建无归属会话
        let ws_b = tempfile::tempdir().expect("ws_b");
        let ws_b_str = ws_b.path().display().to_string();
        vcx.update(|_, cx| NavController::open_workspace_new_chat(ws_b_str, Some(true), cx));
        drive_workspace_transition(&mut vcx, &rt);
        assert_emblem_running_and_ticking(&mut vcx, &emblem, "切换目录 B 新会话");

        vcx.update(|_, cx| NavController::clear_workspace_new_chat(cx));
        drive_workspace_transition(&mut vcx, &rt);
        assert_emblem_running_and_ticking(&mut vcx, &emblem, "清除工作区无归属新会话");

        // 4. 空白 NavRoute::Chat 会话（如预填命令或远端刚建连的空会话）
        vcx.update(|_, cx| NavController::open_chat_with_prefill("/help", cx));
        assert_emblem_running_and_ticking(&mut vcx, &emblem, "空白 Chat 路由新会话");

        // 5. 被壳层设置页 / 轨迹模式 / 活跃消息回合遮挡时准确暂停至 0FPS
        vcx.update(|_, cx| {
            let shell_ui = cx.global::<ShellUiHandle>().0.clone();
            shell_ui.update(cx, |s, cx| s.open_settings(None, cx));
        });
        settle_and_draw(&mut vcx);
        assert!(
            vcx.read(|cx| emblem.read(cx).is_paused()),
            "打开设置遮挡时应暂停"
        );

        vcx.update(|_, cx| {
            let shell_ui = cx.global::<ShellUiHandle>().0.clone();
            shell_ui.update(cx, |s, cx| s.close_settings(cx));
            NavController::set_view_mode(ChatViewMode::Trajectory, cx);
        });
        settle_and_draw(&mut vcx);
        assert!(
            vcx.read(|cx| emblem.read(cx).is_paused()),
            "切至轨迹模式时应暂停"
        );

        vcx.update(|_, cx| {
            NavController::set_view_mode(ChatViewMode::Chat, cx);
            let agent = cx.global::<HostRuntime>().agent.clone();
            let store = cx.global::<AgentStoreHandle>().0.clone();
            store.update(cx, |s, cx| {
                s.ingest_foreground_batch(
                    &[Event::new(
                        "s-1",
                        EventMsg::TurnStarted(TurnStartedEvent {
                            turn_id: TurnId::new(),
                            user_message_id: None,
                        }),
                    )],
                    false,
                    &agent,
                    cx,
                );
            });
        });
        settle_and_draw(&mut vcx);
        assert!(
            vcx.read(|cx| emblem.read(cx).is_paused()),
            "存在消息回合时应暂停"
        );

        // 6. 已有消息后再次点击新建会话回到首页：应重新清零并恢复雄鸡动效
        vcx.update(|_, cx| NavController::start_new_chat(cx));
        drive_workspace_transition(&mut vcx, &rt);
        assert_emblem_running_and_ticking(&mut vcx, &emblem, "已有消息后新建会话");
    }
}
