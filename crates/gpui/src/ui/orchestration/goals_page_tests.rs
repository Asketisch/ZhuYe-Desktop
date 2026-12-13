//! `GoalsPageView`（`NavRoute::Goals`）端到端测试：表单校验、进入/退出 Goal 模式与快照状态同步。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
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
async fn goals_page_validates_starts_and_exits_goal_mode_end_to_end(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let ws = tempfile::tempdir().expect("temp goals workspace");
    rt.agent.set_workspace(ws.path().to_path_buf());
    let mut cfg = zhuye_config::ZhuyeConfig::default();
    cfg.active.group = Some("g-goal".into());
    cfg.model_group
        .push(zhuye_config::schema::ModelGroupSection {
            id: "g-goal".into(),
            endpoint: "openai".into(),
            api_key: Some("sk-goal-e2e".into()),
            model: Some("gpt-4o".into()),
            ..Default::default()
        });
    rt.block_on(async {
        rt.agent.set_cfg_for_test(cfg);
        rt.agent.install_agent_thread().await;
        assert!(
            rt.agent.model_registry_ready(),
            "配置模型组后 registry 应就绪"
        );
    });

    vcx.update(|_, cx| NavController::navigate(NavRoute::Goals, cx));
    settle(&mut vcx);

    // 1. 空目标描述不得触发进入 Goal 模式，且应发警示 Toast
    click(&mut vcx, "goals-start");
    vcx.read(|cx| {
        assert!(
            !cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .goal_active()
        );
        assert!(services::agent::goal_snapshot(&rt.agent).is_none());
        assert!(
            !cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .toasts()
                .is_empty()
        );
    });

    // 2. 填写目标描述、验证命令与预算后点击启动
    let goals_ent = vcx.read(|cx| {
        shell
            .read(cx)
            .goals_page
            .clone()
            .expect("goals_page mounted")
    });
    vcx.update(|window, cx| {
        goals_ent.update(cx, |view, cx| {
            view.goal_in
                .update(cx, |s, cx| s.set_value("完成全链路验证", window, cx));
            view.verify_in
                .update(cx, |s, cx| s.set_value("echo verified", window, cx));
            view.budget_in
                .update(cx, |s, cx| s.set_value("4096", window, cx));
        });
    });
    settle(&mut vcx);

    click(&mut vcx, "goals-start");
    for _ in 0..25 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
        if services::agent::goal_snapshot(&rt.agent).is_some() {
            break;
        }
    }

    let snap = services::agent::goal_snapshot(&rt.agent).expect("应已挂载 GoalState 快照");
    assert_eq!(snap.goal, "完成全链路验证");
    assert_eq!(snap.token_budget, Some(4096));
    vcx.read(|cx| {
        assert!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .goal_active()
        );
    });
    assert!(
        vcx.debug_bounds("goals-exit").is_some(),
        "Goal 激活后页面顶栏应渲染退出按钮 goals-exit"
    );

    // 3. 点击退出按钮卸载 Goal 模式
    click(&mut vcx, "goals-exit");
    for _ in 0..20 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
        if services::agent::goal_snapshot(&rt.agent).is_none() {
            break;
        }
    }

    assert!(services::agent::goal_snapshot(&rt.agent).is_none());
    vcx.read(|cx| {
        assert!(
            !cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .goal_active()
        );
    });
    assert!(
        vcx.debug_bounds("goals-exit").is_none(),
        "退出 Goal 模式后应隐藏 goals-exit 按钮"
    );
}
