//! 模型热切换与智能提示词自动重算/通知回归测试。

use zhuye_protocol::{EventMsg, PromptSelection, ThreadId};

use super::hot_reload_provider_stack;
use crate::state::MinimalAgent;

fn cfg_with_group_model(group: &str, model: &str) -> zhuye_config::ZhuyeConfig {
    zhuye_config::load_from_str(&format!(
        "[[model_group]]\nid = \"{group}\"\nendpoint = \"openai\"\nmodel = \"{model}\"\n\n\
         [active]\ngroup = \"{group}\"\n"
    ))
    .expect("config parses")
}

#[tokio::test]
async fn unbound_placeholder_updates_model_and_switches_smart_prompt_only_when_profile_changes() {
    let agent = MinimalAgent::new_empty_isolated();
    let init = cfg_with_group_model("qwen", "qwen3.8-max");
    *agent.inner.cfg.write() = init.clone();
    agent.install_agent_thread().await;
    assert!(agent.bound_session_id().is_none());

    // 开启智能提示词模式。
    let thread = agent.current_thread().expect("placeholder thread");
    *thread.config().prompt_selection.write() = Some(PromptSelection::Auto);
    assert_eq!(thread.config().current_model(), "qwen/qwen3.8-max");

    let mut rx = agent.subscribe_session();

    // 1. 跨家族切换至 autoclaw-cn/zai_glm-5.3-flash：占位线程模型同步刷新并广播 PromptSwitched(glm)。
    let glm_cfg = cfg_with_group_model("autoclaw-cn", "zai_glm-5.3-flash");
    *agent.inner.cfg.write() = glm_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &init, &glm_cfg)
            .await
            .is_none()
    );
    assert_eq!(
        agent.current_thread().unwrap().config().current_model(),
        "autoclaw-cn/zai_glm-5.3-flash"
    );
    let ev = rx.try_recv().expect("跨家族切模型应广播 PromptSwitched");
    match ev.msg {
        EventMsg::PromptSwitched(ps) => {
            assert_eq!(ps.action, "auto_model_switch");
            assert_eq!(ps.selection, PromptSelection::Auto);
            assert_eq!(ps.profile, "glm");
            assert!(ps.fallback_reason.is_none());
        }
        other => panic!("期望 PromptSwitched，实际: {other:?}"),
    }

    // 2. 同家族切换至 zhipu/glm-5：解析结果同为 glm，不得重复广播切换事件。
    let glm2_cfg = cfg_with_group_model("zhipu", "glm-5");
    *agent.inner.cfg.write() = glm2_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &glm_cfg, &glm2_cfg)
            .await
            .is_none()
    );
    assert_eq!(
        agent.current_thread().unwrap().config().current_model(),
        "zhipu/glm-5"
    );
    assert!(
        rx.try_recv().is_err(),
        "同家族模型命中同一提示词方案时不应触发冗余切换事件"
    );

    // 3. 切换至无专属方案的未知模型：应广播回落默认提示词。
    let unknown_cfg = cfg_with_group_model("mystery", "unknown-x1");
    *agent.inner.cfg.write() = unknown_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &glm2_cfg, &unknown_cfg)
            .await
            .is_none()
    );
    let ev2 = rx.try_recv().expect("切到未知模型应广播回落默认");
    match ev2.msg {
        EventMsg::PromptSwitched(ps) => {
            assert_eq!(ps.selection, PromptSelection::Auto);
            assert_eq!(ps.profile, "default");
            assert!(ps.fallback_reason.is_some());
        }
        other => panic!("期望 PromptSwitched，实际: {other:?}"),
    }
}

#[tokio::test]
async fn bound_session_forced_rebind_preserves_auto_selection_and_manual_mode_stays_silent() {
    let agent = MinimalAgent::new_empty_isolated();
    let init = cfg_with_group_model("qwen", "qwen3.8-max");
    *agent.inner.cfg.write() = init.clone();
    agent.install_agent_thread().await;

    let sid = ThreadId::new();
    agent.sessions().rebind(&agent, sid, vec![], None).unwrap();
    *agent
        .current_thread()
        .unwrap()
        .config()
        .prompt_selection
        .write() = Some(PromptSelection::Auto);

    let mut rx = agent.subscribe_session();

    // 活跃会话切模型触发 rebind_forced：新线程必须保留 Auto 并切换到 glm。
    let glm_cfg = cfg_with_group_model("autoclaw-cn", "zai_glm-5.3-flash");
    *agent.inner.cfg.write() = glm_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &init, &glm_cfg)
            .await
            .is_none()
    );
    let rebound = agent.current_thread().unwrap();
    assert_eq!(
        rebound.config().current_prompt_selection(),
        PromptSelection::Auto,
        "强制重绑必须保留会话级智能提示词模式"
    );
    let ev = rx.try_recv().expect("活跃会话智能模式切模型应广播切换事件");
    assert!(matches!(
        ev.msg,
        EventMsg::PromptSwitched(ps) if ps.profile == "glm" && ps.selection == PromptSelection::Auto
    ));

    // 手动固定提示词模式下切模型：保持手动方案且不发出智能切换事件。
    *rebound.config().prompt_selection.write() = Some(PromptSelection::Manual {
        profile: "qwen3.8-max".into(),
    });
    let ds_cfg = cfg_with_group_model("deepseek", "deepseek-v4-flash");
    *agent.inner.cfg.write() = ds_cfg.clone();
    assert!(
        hot_reload_provider_stack(&agent, &glm_cfg, &ds_cfg)
            .await
            .is_none()
    );
    assert_eq!(
        agent
            .current_thread()
            .unwrap()
            .config()
            .current_prompt_selection(),
        PromptSelection::Manual {
            profile: "qwen3.8-max".into(),
        }
    );
    assert!(
        rx.try_recv().is_err(),
        "非智能提示词模式切模型不得发出自动切换事件"
    );
}
