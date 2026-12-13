//! `ModelsPageView`（`NavRoute::Models`）与 `PromptsPageView`（`NavRoute::Prompts`）端到端测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::{CredentialConfig, ModelGroupSection};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在 `{id}`"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

#[gpui_kit::test]
async fn models_and_prompts_pages_switch_group_effort_and_send_preset_end_to_end(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let mut cfg = ZhuyeConfig::default();
    cfg.active.group = Some("grp-a".into());
    cfg.model_group = vec![
        ModelGroupSection {
            id: "grp-a".into(),
            label: Some("Group A".into()),
            endpoint: "openai".into(),
            base_url: Some("https://api.openai.com/v1".into()),
            model: Some("gpt-4o".into()),
            credentials: vec![CredentialConfig {
                label: "k1".into(),
                api_key: "sk-test-a".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        ModelGroupSection {
            id: "grp-b".into(),
            label: Some("Group B".into()),
            endpoint: "openai".into(),
            base_url: Some("https://api.openai.com/v1".into()),
            model: Some("o3".into()),
            credentials: vec![CredentialConfig {
                label: "k2".into(),
                api_key: "sk-test-b".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    ];
    let toml_cfg = toml::to_string_pretty(&cfg).expect("serialize cfg");
    rt.block_on(async {
        services::config::save_config(&rt.agent, &toml_cfg)
            .await
            .expect("save two model groups");
        rt.agent.install_agent_thread().await;
    });

    // 1. ModelsPageView 切换默认模型组与推理强度
    vcx.update(|_, cx| NavController::navigate(NavRoute::Models, cx));
    settle(&mut vcx);

    click(&mut vcx, "mg-sw-grp-b");
    for _ in 0..20 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
        if rt
            .agent
            .read_cfg(|c| c.active.group.as_deref() == Some("grp-b"))
        {
            break;
        }
    }
    assert_eq!(
        rt.agent.read_cfg(|c| c.active.group.clone()).as_deref(),
        Some("grp-b")
    );

    let supported = services::effort::effort_capability(&rt.agent).supported;
    if let Some(target) = supported.iter().find(|s| *s != "low").cloned() {
        let btn_id: &'static str = Box::leak(format!("eff-pg-{target}").into_boxed_str());
        click(&mut vcx, btn_id);
        for _ in 0..15 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
            settle(&mut vcx);
            if services::effort::get_effort(&rt.agent) == target {
                break;
            }
        }
        assert_eq!(services::effort::get_effort(&rt.agent), target);
    }

    // 2. PromptsPageView 展开生效 System Prompt、预览并发送预设模板
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(1600.0)));
    vcx.update(|_, cx| NavController::navigate(NavRoute::Prompts, cx));
    settle(&mut vcx);

    click(&mut vcx, "pr-eff-toggle");
    // 收起 Effective System Prompt 预览，确保下方预设卡片完全处于可视区内
    click(&mut vcx, "pr-eff-toggle");
    click(&mut vcx, "pr-tog-review");
    click(&mut vcx, "pr-send-review");

    vcx.update(|_, cx| {
        assert_ne!(NavController::entity(cx).read(cx).route, NavRoute::Prompts);
        assert!(
            !cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .turns()
                .is_empty(),
            "点击发送预设后应在对话中创建首轮记录"
        );
    });
}
