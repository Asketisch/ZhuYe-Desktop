//! 斜杠 `Tab` 补全、提示词级联弹层独立滚动、`/plan` 附带图片自动切换计划模式、以及编辑历史消息先回退再重发回归测试。

use gpui_kit::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::prompts::PromptCatalogSnapshot;
use zhuye_desktop_host::state::MinimalAgent;
use zhuye_protocol::{
    EventMsg, PermissionMode, PromptGroup, PromptVariantRef, RolloutRecord, TurnId, UserInputItem,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{AgentStoreHandle, Turn, TurnItem, TurnRunStatus};
use crate::ui::conversation::activity::{edit_rewind_target_for, rollout_or_turn_id};
use crate::ui::input::composer::StagedAttachment;
use crate::ui::input::pickers::ActivePicker;
use crate::ui::input::slash_popup::filter_slash_suggestions;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn setup(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::Entity<crate::ui::HarnessAppShell>,
    VisualTestContext,
    std::sync::Arc<tokio::runtime::Runtime>,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    settle(&mut vcx);
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().tokio.clone());
    (shell, vcx, rt)
}

/// 排空 session 广播并同步喂入 `AgentStore::ingest_foreground_batch`（模拟真实桌面事件泵）。
fn pump_store_events(
    vcx: &mut VisualTestContext,
    rt: &tokio::runtime::Runtime,
    rx: &mut tokio::sync::broadcast::Receiver<zhuye_protocol::Event>,
    agent: &MinimalAgent,
    rounds: usize,
    stop_when: impl Fn(&[EventMsg]) -> bool,
) -> Vec<EventMsg> {
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let mut all = Vec::new();
    for _ in 0..rounds {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        let mut batch = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            all.push(ev.msg.clone());
            batch.push(ev);
        }
        if !batch.is_empty() {
            vcx.update(|_, cx| {
                store.update(cx, |s, cx| {
                    s.ingest_foreground_batch(&batch, false, agent, cx)
                });
            });
        }
        settle(vcx);
        if stop_when(&all) {
            break;
        }
    }
    all
}

#[test]
fn edit_rewind_target_prefers_rollout_id_over_frontend_sub_id() {
    let live_turn = Turn {
        id: "frontend-sub-id".to_string(),
        rollout_id: Some("11111111-1111-1111-1111-111111111111".to_string()),
        items: vec![TurnItem::UserText {
            text: "edited text".to_string(),
        }],
        status: TurnRunStatus::Done,
        tokens: None,
        duration_ms: None,
        completed_at: None,
        complete_status: None,
    };
    let turns = [live_turn];
    assert_eq!(
        edit_rewind_target_for(&turns, "frontend-sub-id"),
        Some((
            "11111111-1111-1111-1111-111111111111".to_string(),
            "edited text".to_string(),
        ))
    );
    assert_eq!(
        rollout_or_turn_id(&turns, "frontend-sub-id"),
        "11111111-1111-1111-1111-111111111111"
    );
}

#[gpui_kit::test]
async fn slash_tab_completes_selected_command_and_arrow_navigates(cx: &mut TestAppContext) {
    let (shell, mut vcx, _rt) = setup(cx);
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());

    // 点击输入区聚焦后真实键入 `/pl`，命中 `/plan`，按 Tab 应直接填入 `/plan ` 而非插入制表符或切走焦点。
    let input_bounds = vcx.debug_bounds("comp-input-wrap").unwrap();
    vcx.simulate_click(input_bounds.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.simulate_input("/pl");
    settle(&mut vcx);
    vcx.read(|cx| {
        assert_eq!(composer.read(cx).slash_query.as_deref(), Some("pl"));
    });
    assert!(vcx.debug_bounds("composer-slash-popup").is_some());

    vcx.simulate_keystrokes("tab");
    settle(&mut vcx);
    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert_eq!(comp.textarea.read(cx).value().as_ref(), "/plan ");
        assert!(comp.slash_query.is_none());
    });

    // 清空后键入 `/`，按 ↓ 切换选中第二项再按 Tab 补全。
    let second_cmd = vcx.read(|cx| {
        let cmds = &composer.read(cx).pickers.read(cx).plugin_cmds;
        filter_slash_suggestions("", cmds)[1].name.clone()
    });
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.clear_after_send(window, cx);
            comp.textarea.update(cx, |st, cx| st.focus(window, cx));
        });
    });
    settle(&mut vcx);
    vcx.simulate_input("/");
    settle(&mut vcx);
    vcx.simulate_keystrokes("down");
    settle(&mut vcx);
    vcx.read(|cx| assert_eq!(composer.read(cx).slash_idx, 1));

    vcx.simulate_keystrokes("tab");
    settle(&mut vcx);
    vcx.read(|cx| {
        assert_eq!(
            composer.read(cx).textarea.read(cx).value().as_ref(),
            format!("/{second_cmd} ")
        );
    });

    // Esc 仅关闭 `/` 浮层，不误清已输入前缀。
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.clear_after_send(window, cx);
            comp.textarea.update(cx, |st, cx| st.focus(window, cx));
        });
    });
    settle(&mut vcx);
    vcx.simulate_input("/pl");
    settle(&mut vcx);
    assert!(vcx.read(|cx| composer.read(cx).slash_query.is_some()));
    vcx.simulate_keystrokes("escape");
    settle(&mut vcx);
    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert!(comp.slash_query.is_none());
        assert_eq!(comp.textarea.read(cx).value().as_ref(), "/pl");
    });
}

#[gpui_kit::test]
async fn prompt_cascading_popup_scrolls_down_without_jitter_when_level2_open(
    cx: &mut TestAppContext,
) {
    let (shell, mut vcx, _rt) = setup(cx);
    let pickers = vcx.read(|cx| {
        shell
            .read(cx)
            .chat
            .read(cx)
            .composer
            .read(cx)
            .pickers
            .clone()
    });

    let groups: Vec<PromptGroup> = (0..16)
        .map(|i| PromptGroup {
            id: format!("vendor-{i}"),
            label: format!("Vendor {i}"),
            family_layer: format!("vendor-{i}"),
            variants: vec![
                PromptVariantRef {
                    id: format!("vendor-{i}/fast"),
                    label: "Fast".to_string(),
                },
                PromptVariantRef {
                    id: format!("vendor-{i}/deep"),
                    label: "Deep".to_string(),
                },
            ],
        })
        .collect();

    vcx.update(|_, cx| {
        pickers.update(cx, |st, cx| {
            st.prompt_catalog = PromptCatalogSnapshot {
                groups,
                ..Default::default()
            };
            st.active_picker = Some(ActivePicker::Prompt);
            st.active_prompt_group = Some("vendor-0".to_string());
            cx.notify();
        });
    });
    settle(&mut vcx);

    let level1 = vcx
        .debug_bounds("prompt-level1-pane")
        .expect("左侧一级提示词列表应渲染");
    assert!(
        vcx.debug_bounds("prompt-level2-pane").is_some(),
        "右侧二级模型面板同时打开"
    );
    let first_before = vcx
        .debug_bounds("pr-group-vendor-0")
        .expect("应渲染首个厂商分组行");

    // 向下滚动左侧一级面板，验证即使右侧二级短列表同帧存在也不会抢占共享 ScrollHandle 回弹归零。
    vcx.simulate_event(ScrollEvent {
        position: level1.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-160.0))),
        ..Default::default()
    });
    settle(&mut vcx);
    let first_after_1 = vcx.debug_bounds("pr-group-vendor-0").unwrap();
    settle(&mut vcx);
    let first_after_2 = vcx.debug_bounds("pr-group-vendor-0").unwrap();

    assert!(
        first_after_1.origin.y < first_before.origin.y - px(20.0),
        "提示词一级列表应向下滚动，而非被二级面板重置: before={first_before:?}, after={first_after_1:?}"
    );
    assert_eq!(
        first_after_1.origin.y, first_after_2.origin.y,
        "重绘后滚动位置不得抖动回弹"
    );
}

#[gpui_kit::test]
async fn plan_slash_with_image_attachment_and_edit_rewind_order_work(cx: &mut TestAppContext) {
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_ws = MinimalAgent::workspace_override();

    let (shell, mut vcx, rt) = setup(cx);
    let ws = tempfile::tempdir().expect("ws");
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    agent.set_workspace(ws.path().to_path_buf());
    rt.block_on(async {
        *agent.cfg().write() = zhuye_config::ZhuyeConfig::default();
        agent.install_agent_thread().await;
    });
    let mut rx = agent.subscribe_session();

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    let chat = vcx.read(|cx| shell.read(cx).chat.clone());

    // 1. 先发送第一轮普通消息。
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea
                .update(cx, |st, cx| st.set_value("old wrong message", window, cx));
        });
    });
    settle(&mut vcx);
    let send_btn = vcx.debug_bounds("comp-send-btn").unwrap();
    vcx.simulate_click(send_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let evs1 = pump_store_events(&mut vcx, &rt, &mut rx, &agent, 40, |msgs| {
        msgs.iter()
            .any(|m| matches!(m, EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_)))
    });
    assert!(
        evs1.iter().any(|m| matches!(m, EventMsg::TurnStarted(_))),
        "首轮应收到 TurnStarted: {evs1:?}"
    );

    let (turn1_ui_id, turn1_rollout_id, sid) = vcx.read(|cx| {
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        let t = &st.turns()[0];
        (
            t.id.clone(),
            t.rollout_id.clone().expect("实时回合应已写入 rollout_id"),
            st.loaded_session_id().expect("已绑定会话").to_owned(),
        )
    });
    assert_ne!(turn1_ui_id, turn1_rollout_id);

    // 2. 点击编辑该历史回合，附带 PNG 截图并改写为 `/plan inspect chart` 再发送。
    vcx.update(|window, cx| {
        chat.update(cx, |cv, cx| cv.edit_turn(turn1_ui_id.clone(), window, cx));
        composer.update(cx, |comp, cx| {
            assert_eq!(
                comp.edit_rewind_turn.as_deref(),
                Some(turn1_rollout_id.as_str()),
                "编辑回填的回退目标应使用持久化 rollout_id"
            );
            comp.attachments.push(StagedAttachment::Image {
                name: "chart.png".to_string(),
                mime: "image/png".to_string(),
                bytes: vec![137, 80, 78, 71],
                data_url: String::new(),
                thumb: None,
            });
            comp.textarea
                .update(cx, |st, cx| st.set_value("/plan inspect chart", window, cx));
        });
    });
    settle(&mut vcx);
    let send_btn = vcx.debug_bounds("comp-send-btn").unwrap();
    vcx.simulate_click(send_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let evs2 = pump_store_events(&mut vcx, &rt, &mut rx, &agent, 50, |msgs| {
        msgs.iter().any(|m| matches!(m, EventMsg::TurnRewound(_)))
            && msgs
                .iter()
                .any(|m| matches!(m, EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_)))
    });

    let rewind_pos = evs2
        .iter()
        .position(|m| {
            matches!(
                m,
                EventMsg::TurnRewound(ev) if ev.to_turn_id.as_deref() == Some(turn1_rollout_id.as_str())
            )
        })
        .expect("重发前必须先完成对旧 rollout_id 的 TurnRewound");
    let started_pos = evs2
        .iter()
        .position(|m| matches!(m, EventMsg::TurnStarted(_)))
        .expect("回退后新回合应启动 TurnStarted");
    assert!(
        rewind_pos < started_pos,
        "TurnRewound 必须严格早于新 TurnStarted: {evs2:?}"
    );
    assert!(
        evs2.iter().any(|m| matches!(
            m,
            EventMsg::PermissionModeChanged(ev) if ev.to == PermissionMode::Plan
        )),
        "附带图片发送 `/plan ...` 必须切换为 PermissionMode::Plan: {evs2:?}"
    );

    vcx.read(|cx| {
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert_eq!(st.permission_mode(), "plan");
        assert_eq!(st.turns().len(), 1, "旧回合应被回退且仅保留新编辑回合");
        assert!(st.turns()[0].items.iter().any(|it| matches!(
            it,
            TurnItem::UserText { text } if text == "inspect chart"
        )));
    });

    // 验证磁盘 rollout 中仅剩修改后的文本与图片，旧消息已被截断清除。
    let tid = zhuye_protocol::ThreadId::parse_str(&sid).unwrap();
    let records = rt
        .block_on(async { services::sessions::replay_session_records(tid).await })
        .expect("replay");
    let user_texts: Vec<String> = records
        .iter()
        .filter_map(|r| match r {
            RolloutRecord::Message { content, .. } => {
                let items: Vec<UserInputItem> = serde_json::from_value(content.clone()).ok()?;
                Some(
                    items
                        .into_iter()
                        .filter_map(|i| match i {
                            UserInputItem::Text { text } => Some(text),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join(""),
                )
            }
            _ => None,
        })
        .collect();
    assert!(
        !user_texts.iter().any(|t| t.contains("old wrong message")),
        "rollout 历史中不应再保留已编辑的旧消息: {user_texts:?}"
    );
    assert!(
        user_texts.iter().any(|t| t == "inspect chart"),
        "rollout 历史应保留剥离 `/plan ` 后的新消息: {user_texts:?}"
    );

    // 3. 附带图片但仅输入无正文 `/plan` 时，同样切换为 Plan 模式并把附件送出（不得丢失附件）。
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.attachments.push(StagedAttachment::Image {
                name: "bare-plan.png".to_string(),
                mime: "image/png".to_string(),
                bytes: vec![137, 80, 78, 71],
                data_url: String::new(),
                thumb: None,
            });
            comp.textarea
                .update(cx, |st, cx| st.set_value("/plan", window, cx));
            comp.submit(window, cx);
        });
    });
    settle(&mut vcx);
    let evs3 = pump_store_events(&mut vcx, &rt, &mut rx, &agent, 40, |msgs| {
        msgs.iter()
            .any(|m| matches!(m, EventMsg::TurnComplete(_) | EventMsg::TurnAborted(_)))
    });
    if let Some(prev) = prev_ws {
        agent.set_workspace(prev);
    }
    assert!(
        evs3.iter().any(|m| matches!(m, EventMsg::TurnStarted(_))),
        "无正文 `/plan` 配图片也应正常发起计划模式回合: {evs3:?}"
    );
    vcx.read(|cx| {
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert_eq!(st.permission_mode(), "plan");
        assert_eq!(st.turns().len(), 2);
        assert!(
            st.turns()[1]
                .items
                .iter()
                .any(|it| matches!(it, TurnItem::UserAttachments { attachments } if !attachments.is_empty())),
            "无正文 `/plan` 提交的附件不得丢失"
        );
    });
    let _ = TurnId::new();
}
