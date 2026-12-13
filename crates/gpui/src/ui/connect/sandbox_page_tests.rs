//! OS 沙箱页出站网络、`.git` 保护及域名白名单与严格模式测试。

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
                st.set_value("api.example.com, *.example.org", window, cx)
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
                vec!["api.example.com".to_string(), "*.example.org".to_string()]
            );
            assert!(cfg.sandbox.strict_network);
        });
    });
}

#[gpui_kit::test]
async fn sandbox_page_toggles_os_level_and_git_lock_auto_and_refreshes(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        let agent = &cx.global::<HostRuntime>().agent;
        let mut cfg = agent.cfg_snapshot();
        cfg.sandbox.os_level = Some(false);
        cfg.sandbox.protect_git = Some(false);
        agent.set_cfg_for_test(cfg);
        NavController::navigate(NavRoute::Sandbox, cx);
    });
    settle(&mut vcx);

    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let click_and_pump = |vcx: &mut VisualTestContext, id: &'static str| {
        let btn = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("应存在按钮 {id}"));
        vcx.simulate_click(btn.center(), Modifiers::default());
        for _ in 0..8 {
            host.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
            settle(vcx);
        }
    };

    click_and_pump(&mut vcx, "sbx-git-lock");
    vcx.read(|cx| {
        assert_eq!(
            cx.global::<HostRuntime>()
                .agent
                .read_cfg(|cfg| cfg.sandbox.protect_git),
            Some(true),
            "点击 sbx-git-lock 后应写入 protect_git = Some(true)"
        );
    });

    click_and_pump(&mut vcx, "sbx-git-auto");
    vcx.read(|cx| {
        assert_eq!(
            cx.global::<HostRuntime>()
                .agent
                .read_cfg(|cfg| cfg.sandbox.protect_git),
            None,
            "点击 sbx-git-auto 后应恢复 protect_git = None"
        );
    });

    click_and_pump(&mut vcx, "sbx-toggle-cfg");
    vcx.read(|cx| {
        assert_eq!(
            cx.global::<HostRuntime>()
                .agent
                .read_cfg(|cfg| cfg.sandbox.os_level),
            Some(true),
            "点击 sbx-toggle-cfg 后应开启 OS 沙箱开关"
        );
    });

    click_and_pump(&mut vcx, "sbx-refresh");
}

#[gpui_kit::test]
async fn settings_embeds_sandbox_and_trace_without_back_buttons(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.0), gpui_kit::px(900.0)));

    vcx.update(|_, cx| NavController::open_settings_tab("sandbox", cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("sbx-toggle-cfg").is_some(),
        "设置页内嵌 sandbox 标签应渲染配置开关"
    );
    assert!(
        vcx.debug_bounds("sbx-back").is_none(),
        "嵌入设置页时应隐藏独立返回按钮 sbx-back"
    );

    vcx.update(|_, cx| NavController::open_settings_tab("trace", cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("tr-tab-Calls").is_some(),
        "设置页内嵌 trace 标签应渲染 Trace 页签"
    );
    assert!(
        vcx.debug_bounds("trace-back").is_none(),
        "嵌入设置页时应隐藏独立返回按钮 trace-back"
    );
}
