//! OS 沙箱页出站网络、`.git` 保护及域名白名单与严格模式测试（从 `sandbox_page.rs` 拆出，守 500 行预算）。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

use crate::app::HostRuntime;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn sandbox_page_toggles_outbound_network_and_updates_status(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        let agent = &cx.global::<HostRuntime>().agent;
        let mut cfg = agent.cfg_snapshot();
        cfg.sandbox.allow_network = false;
        agent.set_cfg_for_test(cfg);
        NavController::navigate(NavRoute::Sandbox, cx);
    });
    settle(&mut vcx);

    let btn = vcx
        .debug_bounds("sbx-toggle-net")
        .expect("沙箱页应渲染出站网络开关 sbx-toggle-net");
    vcx.simulate_click(btn.center(), Modifiers::default());
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    for _ in 0..8 {
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
    }
    vcx.read(|cx| {
        assert!(
            cx.global::<HostRuntime>()
                .agent
                .read_cfg(|cfg| cfg.sandbox.allow_network),
            "点击 sbx-toggle-net 后应开启 [sandbox].allow_network"
        );
    });
}

#[gpui_kit::test]
async fn sandbox_page_toggles_protect_git_and_updates_status(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        let agent = &cx.global::<HostRuntime>().agent;
        let mut cfg = agent.cfg_snapshot();
        cfg.sandbox.protect_git = None;
        agent.set_cfg_for_test(cfg);
        NavController::navigate(NavRoute::Sandbox, cx);
    });
    settle(&mut vcx);

    let allow_btn = vcx
        .debug_bounds("sbx-git-allow")
        .expect("沙箱页应渲染放行 .git 按钮 sbx-git-allow");
    vcx.simulate_click(allow_btn.center(), Modifiers::default());
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    for _ in 0..8 {
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
    }
    vcx.read(|cx| {
        assert_eq!(
            cx.global::<HostRuntime>()
                .agent
                .read_cfg(|cfg| cfg.sandbox.protect_git),
            Some(false),
            "点击 sbx-git-allow 后应写入 protect_git = Some(false)"
        );
    });
}

#[gpui_kit::test]
async fn sandbox_page_saves_network_allowlist_and_strict_flag(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        NavController::navigate(NavRoute::Sandbox, cx);
    });
    settle(&mut vcx);

    vcx.update(|window, cx| {
        let sbx_ent = shell
            .read(cx)
            .sandbox_page
            .as_ref()
            .expect("sandbox page mounted")
            .clone();
        sbx_ent.update(cx, |view, cx| {
            view.in_allowlist.update(cx, |st, cx| {
                st.set_value("api.openai.com, *.github.com", window, cx)
            });
            view.strict_network = true;
            cx.notify();
        });
    });
    settle(&mut vcx);

    let save_btn = vcx
        .debug_bounds("sbx-save-net-policy")
        .expect("沙箱页应渲染保存网络策略按钮 sbx-save-net-policy");
    vcx.simulate_click(save_btn.center(), Modifiers::default());
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    for _ in 0..8 {
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        settle(&mut vcx);
    }
    vcx.read(|cx| {
        cx.global::<HostRuntime>().agent.read_cfg(|cfg| {
            assert_eq!(
                cfg.sandbox.network_allowlist,
                vec!["api.openai.com".to_string(), "*.github.com".to_string()]
            );
            assert!(cfg.sandbox.strict_network);
        });
    });
}
