//! 原生菜单命令（`About` / `CycleModel` / `CycleReasoning`）端到端测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::{CredentialConfig, ModelGroupSection};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::os::actions::{MenuActionDispatcher, MenuCommand};
use crate::stores::{AgentStoreHandle, ShellUiHandle};
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn menu_about_opens_and_closes_dialog(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        MenuActionDispatcher::emit(MenuCommand::About, cx);
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        assert!(cx.global::<ShellUiHandle>().0.read(cx).about_open);
    });
    assert!(
        vcx.debug_bounds("about-dialog-card").is_some(),
        "触发 MenuCommand::About 后应渲染关于弹窗卡片 about-dialog-card"
    );

    let close_pt = vcx
        .debug_bounds("about-dialog-close")
        .expect("关于弹窗应有关闭按钮 about-dialog-close")
        .center();
    vcx.simulate_click(close_pt, Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        assert!(!cx.global::<ShellUiHandle>().0.read(cx).about_open);
    });
    assert!(
        vcx.debug_bounds("about-dialog-card").is_none(),
        "关闭后关于弹窗应卸载"
    );
}

#[gpui_kit::test]
async fn menu_cycle_model_rotates_configured_groups_and_notifies(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let mut cfg = ZhuyeConfig::default();
    cfg.active.group = Some("grp-alpha".into());
    cfg.model_group = vec![
        ModelGroupSection {
            id: "grp-alpha".into(),
            label: Some("Alpha".into()),
            endpoint: "openai".into(),
            base_url: Some("https://api.openai.com/v1".into()),
            model: Some("gpt-4o".into()),
            credentials: vec![CredentialConfig {
                label: "k1".into(),
                api_key: "sk-alpha".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
        ModelGroupSection {
            id: "grp-beta".into(),
            label: Some("Beta".into()),
            endpoint: "openai".into(),
            base_url: Some("https://api.openai.com/v1".into()),
            model: Some("o3".into()),
            credentials: vec![CredentialConfig {
                label: "k2".into(),
                api_key: "sk-beta".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    ];
    let toml_cfg = toml::to_string_pretty(&cfg).expect("serialize cfg");
    rt.block_on(async {
        services::config::save_config(&rt.agent, &toml_cfg)
            .await
            .expect("save config");
        rt.agent.install_agent_thread().await;
    });

    let rev_before = vcx.update(|_, cx| NavController::entity(cx).read(cx).model_config_rev);
    vcx.update(|_, cx| MenuActionDispatcher::emit(MenuCommand::CycleModel, cx));
    for _ in 0..25 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
        if rt
            .agent
            .read_cfg(|c| c.active.group.as_deref() == Some("grp-beta"))
        {
            break;
        }
    }
    assert_eq!(
        rt.agent.read_cfg(|c| c.active.group.clone()).as_deref(),
        Some("grp-beta"),
        "首次 CycleModel 应从 grp-alpha 切换到 grp-beta"
    );
    vcx.update(|_, cx| {
        assert!(
            NavController::entity(cx).read(cx).model_config_rev > rev_before,
            "切换模型组后应递增 model_config_rev 通知 UI 刷新"
        );
    });

    vcx.update(|_, cx| MenuActionDispatcher::emit(MenuCommand::CycleModel, cx));
    for _ in 0..25 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
        if rt
            .agent
            .read_cfg(|c| c.active.group.as_deref() == Some("grp-alpha"))
        {
            break;
        }
    }
    assert_eq!(
        rt.agent.read_cfg(|c| c.active.group.clone()).as_deref(),
        Some("grp-alpha"),
        "第二次 CycleModel 应环回 grp-alpha"
    );
}

#[gpui_kit::test]
async fn menu_cycle_reasoning_rotates_all_supported_levels_and_syncs_mirror(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let mut cfg = ZhuyeConfig::default();
    cfg.active.group = Some("grp-reason".into());
    cfg.model_group = vec![ModelGroupSection {
        id: "grp-reason".into(),
        label: Some("Reason".into()),
        endpoint: "openai".into(),
        base_url: Some("https://api.openai.com/v1".into()),
        model: Some("o3".into()),
        credentials: vec![CredentialConfig {
            label: "k1".into(),
            api_key: "sk-reason".into(),
            ..Default::default()
        }],
        ..Default::default()
    }];
    let toml_cfg = toml::to_string_pretty(&cfg).expect("serialize cfg");
    rt.block_on(async {
        services::config::save_config(&rt.agent, &toml_cfg)
            .await
            .expect("save config");
        rt.agent.install_agent_thread().await;
    });

    let cap = services::effort::effort_capability(&rt.agent);
    assert!(
        cap.supported.len() >= 3,
        "测试模型应至少支持 3 档推理强度: {:?}",
        cap.supported
    );

    let mut visited = vec![services::effort::get_effort(&rt.agent)];
    for step in 0..cap.supported.len() {
        let prev = services::effort::get_effort(&rt.agent);
        vcx.update(|_, cx| MenuActionDispatcher::emit(MenuCommand::CycleReasoning, cx));
        for _ in 0..20 {
            rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
            settle(&mut vcx);
            if services::effort::get_effort(&rt.agent) != prev {
                break;
            }
        }
        let now = services::effort::get_effort(&rt.agent);
        assert!(
            cap.supported.contains(&now),
            "第 {step} 步切换结果 `{now}` 必须位于模型支持列表 {:?}",
            cap.supported
        );
        assert_ne!(
            now, prev,
            "第 {step} 步 CycleReasoning 必须真实前进，不能卡死在 Medium"
        );
        visited.push(now.clone());

        vcx.read(|cx| {
            let mirror = cx
                .global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .session()
                .and_then(|s| s.effort)
                .map(services::effort::effort_name);
            assert_eq!(
                mirror,
                Some(now.as_str()),
                "AgentStore 会话镜像的 effort 应与后端保持同步"
            );
        });
    }

    assert_eq!(
        visited.first(),
        visited.last(),
        "完整轮询一圈后应回到初始档位: {visited:?}"
    );
}
