use super::*;
use crate::services;
use crate::state::MinimalAgent;
use zhuye_protocol::{
    AbortReason, Event, EventMsg, GoalStatus, ThreadId, TurnAbortedEvent, TurnId,
};

fn two_group_cfg(active: &str) -> zhuye_config::ZhuyeConfig {
    let mut cfg = zhuye_config::ZhuyeConfig::default();
    cfg.active.group = Some(active.into());
    cfg.model_group
        .push(zhuye_config::schema::ModelGroupSection {
            id: "g-free".into(),
            endpoint: "openai".into(),
            api_key: Some("sk-free-test".into()),
            model: Some("free-model".into()),
            ..Default::default()
        });
    cfg.model_group
        .push(zhuye_config::schema::ModelGroupSection {
            id: "g-paid".into(),
            endpoint: "openai".into(),
            api_key: Some("sk-paid-test".into()),
            model: Some("paid-model".into()),
            ..Default::default()
        });
    cfg
}

#[tokio::test]
async fn active_and_error_aborted_goal_survive_model_switch_and_cold_resume() {
    let agent = MinimalAgent::new_empty_isolated();
    let old_cfg = two_group_cfg("g-free");
    agent.set_cfg_for_test(old_cfg.clone());
    agent.install_agent_thread().await;

    let sid = ThreadId::new();
    services::sessions::bind_session(&agent, sid)
        .await
        .expect("bind session");

    // 1. 进入 Goal 模式并验证侧车落盘。
    services::agent::enter_goal_mode(
        &agent,
        "检查 docs 与实现不一致的地方并修复".into(),
        Some("echo ok".into()),
        Some(50_000),
    )
    .await
    .expect("enter goal");

    let snap = agent.goal_snapshot().expect("Goal 应已进入活跃态");
    assert_eq!(snap.goal, "检查 docs 与实现不一致的地方并修复");
    assert_eq!(snap.verify_command.as_deref(), Some("echo ok"));

    // 2. 模拟当前模型因 404 / 停服触发 TurnAborted(Error)，随后用户切换备用模型组。
    let cur_thread = agent.current_thread().expect("thread");
    goal::track_goal_event(
        &agent.inner,
        &cur_thread,
        Some(sid),
        &Event::new(
            "t-abort",
            EventMsg::TurnAborted(TurnAbortedEvent {
                turn_id: TurnId::new(),
                reason: AbortReason::Error {
                    code: "PROVIDER_ERROR".into(),
                    message: "404 model is no longer available".into(),
                },
            }),
        ),
    );

    let new_cfg = two_group_cfg("g-paid");
    agent.set_cfg_for_test(new_cfg.clone());
    let err = hot_reload_provider_stack(&agent, &old_cfg, &new_cfg).await;
    assert!(err.is_none(), "切模型热重绑不应报错: {err:?}");

    // 切换模型组重建 AgentThread 后，Goal 必须仍然在挂载态保留！
    let after_switch = agent
        .goal_snapshot()
        .expect("切模型重绑后活跃/报错暂停的 Goal 必须无感保活");
    assert_eq!(after_switch.goal, "检查 docs 与实现不一致的地方并修复");
    assert_eq!(after_switch.status, GoalStatus::Active);

    // 3. 修改 [goal].max_turns 触发仅插件热重挂，也不得清掉 Goal。
    let mut goal_cfg = new_cfg.clone();
    goal_cfg.goal = Some(zhuye_config::schema::GoalSection {
        max_turns: Some(24),
        verification_model: None,
        verify_timeout_seconds: None,
    });
    agent.set_cfg_for_test(goal_cfg.clone());
    let err2 = hot_reload_provider_stack(&agent, &new_cfg, &goal_cfg).await;
    assert!(err2.is_none(), "改 [goal] 配置重载不应报错: {err2:?}");
    assert!(
        agent.goal_snapshot().is_some(),
        "仅更新 [goal] 插件配置时不得丢弃当前 Goal"
    );

    // 4. 切走并冷重建会话：应能从侧车读取 recoverable_goal，并通过 resume_goal 一键恢复。
    let other_sid = ThreadId::new();
    services::sessions::bind_session(&agent, other_sid)
        .await
        .expect("bind other");
    // 手动模拟冷启动时线程无内存 Goal（清除缓存并留侧车），然后重绑回 sid。
    services::agent::dismiss_recoverable_goal(&agent, sid, None)
        .await
        .expect("dismiss clear");
    let base = crate::session_replay::sessions_base().expect("sessions base");
    let mut paused_state = after_switch.clone();
    paused_state.turn_count = 6;
    paused_state.tokens_used = 12_345;
    let saved = services::sessions::goal_sidecar::paused_record(
        paused_state,
        "PROVIDER_ERROR",
        Some("model unavailable".into()),
        true,
    );
    services::sessions::goal_sidecar::write_goal_sidecar(&base, sid, &saved).unwrap();

    // 删除该会话在当前协调器后台线程中的暖实例，使重绑走真实冷加载链路。
    let _ = services::sessions::delete_session(&agent, other_sid).await;
    // 用 `deactivate` 等价清退后台缓存中的 `sid`，确保真实冷重放。
    let _ = agent.sessions().deactivate_session(&agent, sid).await;
    services::sessions::goal_sidecar::write_goal_sidecar(&base, sid, &saved).unwrap();

    let (bind_out, _) = services::sessions::bind_session_with_records(&agent, sid)
        .await
        .expect("cold rebind");
    let rec = bind_out
        .recoverable_goal
        .expect("冷重绑既有会话应带回可恢复 Goal 快照");
    assert_eq!(rec.state.turn_count, 6);
    assert_eq!(rec.state.tokens_used, 12_345);
    assert_eq!(rec.stop_code.as_deref(), Some("PROVIDER_ERROR"));

    let restored = services::agent::resume_goal(&agent, rec.state)
        .await
        .expect("resume_goal")
        .expect("应产出已挂载活跃快照");
    assert_eq!(restored.turn_count, 6);
    assert_eq!(restored.tokens_used, 12_345);
    assert_eq!(restored.status, GoalStatus::Active);

    // 清理测试创建的侧车目录/文件。
    let _ = services::sessions::delete_session(&agent, sid).await;
}
