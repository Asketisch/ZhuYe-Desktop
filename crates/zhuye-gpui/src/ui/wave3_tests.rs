//! Wave 3 编排、连接与遥测路由的 GPUI 无头集成测试。

use gpui_kit::{TestAppContext, VisualTestContext};
use zhuye_desktop_host::services;

use crate::stores::ShellUiHandle;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

#[gpui_kit::test]
async fn wave3_routes_render_and_settings_tabs_mount(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    let wave3_routes = [
        NavRoute::Automation,
        NavRoute::Hooks,
        NavRoute::Remote,
        NavRoute::Goals,
        NavRoute::Trace,
        NavRoute::Usage,
        NavRoute::Sandbox,
    ];
    for route in wave3_routes {
        vcx.update(|_, cx| NavController::navigate(route, cx));
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            assert_eq!(NavController::entity(cx).read(cx).route, route);
        });
    }

    for tab in ["remote", "agents", "hooks", "usage"] {
        vcx.update(|_, cx| {
            NavController::open_settings_tab(tab, cx);
            assert_eq!(
                cx.global::<ShellUiHandle>()
                    .0
                    .read(cx)
                    .settings_tab
                    .as_deref(),
                Some(tab)
            );
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            assert!(cx.global::<ShellUiHandle>().0.read(cx).settings_open);
        });
    }

    vcx.update(|_, _cx| {
        assert_eq!(services::telemetry::daily_activity_buckets().len(), 91);
        assert!(services::connect::list_hook_events().len() >= 12);
    });
}
