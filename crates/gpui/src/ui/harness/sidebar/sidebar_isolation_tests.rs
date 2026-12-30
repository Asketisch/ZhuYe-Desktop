//! 端到端无头 UI 窗口-会话严格绑定集成测试（会话 A 流式接收期间打开新目录 X / 回首页防污染）。

use std::sync::Arc;

use gpui_kit::{VisualTestContext, px};
use zhuye_desktop_host::ScopedSessionEvent;
use zhuye_desktop_host::services::sessions::BindSessionOutput;
use zhuye_protocol::event_msg::{AgentMessageDelta, TurnCompleteEvent, TurnStartedEvent};
use zhuye_protocol::{Event, EventMsg, ThreadId, TokenUsage, TurnId, TurnStatus};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn streaming_session_a_does_not_leak_when_opening_new_dir_or_starting_new_chat(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    draw_and_settle(&mut vcx);

    let dir_a = tempfile::tempdir().expect("dir_a");
    let dir_x = tempfile::tempdir().expect("dir_x");
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let agent = host.agent.clone();
    agent.set_workspace(dir_a.path().to_path_buf());
    host.block_on(async {
        agent.set_cfg_for_test(zhuye_config::ZhuyeConfig::default());
        agent.install_agent_thread().await;
    });

    // 1. 打开并绑定会话 A，且让后端 thread 与前端 Store 都处于会话 A 接收流式消息中。
    let sid_a = ThreadId::new();
    let sid_a_str = sid_a.to_string();
    host.block_on(zhuye_desktop_host::services::sessions::bind_session(
        &agent, sid_a,
    ))
    .expect("bind session A");
    vcx.update(|_, cx| {
        let h = cx.global::<AgentStoreHandle>().clone();
        h.0.update(cx, |store, cx| {
            store.complete_session_bind(
                sid_a_str.clone(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
            store.ingest_scoped_batch(
                &[
                    ScopedSessionEvent {
                        session_id: Some(Arc::from(sid_a_str.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::TurnStarted(TurnStartedEvent {
                                turn_id: TurnId::new(),
                                user_message_id: None,
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(Arc::from(sid_a_str.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::AgentMessageDelta(AgentMessageDelta {
                                delta: "会话A首段输出".into(),
                            }),
                        ),
                    },
                ],
                false,
                &agent,
                cx,
            );
        });
        NavController::open_session(sid_a_str.clone(), cx);
    });
    draw_and_settle(&mut vcx);
    assert_eq!(agent.bound_session_id(), Some(sid_a));

    // 2. 用户打开新目录 X：同步切到新目录对应的干净新会话 / Home，同时后台把 A 退居保活。
    let dir_x_str = dir_x.path().display().to_string();
    vcx.update(|_, cx| {
        NavController::open_workspace_new_chat(dir_x_str.clone(), Some(true), cx);
        // 即使紧接着在后端还没返回前、或切完目录后收到 A 的后续响应，也必须被窗口边界隔离进后台。
        let h = cx.global::<AgentStoreHandle>().clone();
        h.0.update(cx, |store, cx| {
            store.ingest_scoped_batch(
                &[
                    ScopedSessionEvent {
                        session_id: Some(Arc::from(sid_a_str.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::AgentMessageDelta(AgentMessageDelta {
                                delta: "会话A后续输出".into(),
                            }),
                        ),
                    },
                    ScopedSessionEvent {
                        session_id: Some(Arc::from(sid_a_str.as_str())),
                        event: Event::new(
                            "turn-a",
                            EventMsg::TurnComplete(TurnCompleteEvent {
                                turn_id: TurnId::new(),
                                usage: TokenUsage::default(),
                                status: TurnStatus::Success,
                                has_pending_continuation: false,
                            }),
                        ),
                    },
                ],
                false,
                &agent,
                cx,
            );
        });
    });

    let mut switched = false;
    for _ in 0..200 {
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        draw_and_settle(&mut vcx);
        if vcx.read(|_| {
            agent.bound_session_id().is_none()
                && agent.active_workspace().as_deref() == Some(dir_x.path())
        }) {
            switched = true;
            break;
        }
    }
    assert!(
        switched,
        "打开新目录 X 后宿主机必须完成工作区切换与会话 A 解绑"
    );

    let (route, loaded_sid, turns_empty, goal_none) = vcx.read(|cx| {
        let nav = cx.global::<crate::ui::nav::NavHandle>().0.read(cx).clone();
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        (
            nav.route,
            store.state().loaded_session_id().map(str::to_owned),
            store.state().turns().is_empty(),
            store.goal_snapshot().is_none(),
        )
    });
    assert_eq!(route, NavRoute::Home);
    assert_eq!(loaded_sid, None);
    assert!(turns_empty, "新目录 X 的会话窗口内绝不能展示会话 A 的消息");
    assert!(goal_none, "新目录 X 的窗口绝不能残留会话 A 的 Goal 状态");

    // 3. 重新打开会话 A 时，后台保留的会话仍能恢复全部回复。
    vcx.update(|_, cx| {
        let h = cx.global::<AgentStoreHandle>().clone();
        h.0.update(cx, |store, cx| {
            store.complete_session_bind(
                sid_a_str.clone(),
                BindSessionOutput {
                    permission_mode: "auto".into(),
                    pending_gates: vec![],
                    prompt_selection: None,
                    recoverable_goal: None,
                    ..Default::default()
                },
                &[],
                &agent,
                cx,
            );
        });
    });
    let restored = vcx.read(|cx| {
        format!(
            "{:?}",
            cx.global::<AgentStoreHandle>().0.read(cx).state().turns()
        )
    });
    assert!(restored.contains("会话A首段输出会话A后续输出"));
}
