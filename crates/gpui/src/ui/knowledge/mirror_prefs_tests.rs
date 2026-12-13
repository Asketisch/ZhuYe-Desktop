//! 无头 UI 测试：验证设置页「下载与更新源」切换与扩展中心 `PreferencesStore` 持久化双向同步。

use gpui_kit::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use zhuye_desktop_host::domain::download_mirrors::{DownloadAccelerationOptions, MirrorMode};
use zhuye_desktop_host::services::download::global_accel_options;

use crate::stores::PreferencesStore;
use crate::ui::knowledge::{MarketplacePageView, MarketplaceTab};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn mirror_mode_persists_between_settings_marketplace_and_host(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    // 1. 切换全局偏好为 DirectFirst + 自定义代理，验证持久化与宿主机全局状态同步。
    vcx.update(|_, cx| {
        cx.global::<PreferencesStore>()
            .set_download_accel(DownloadAccelerationOptions {
                mode: MirrorMode::DirectFirst,
                custom_mirror: Some("https://gh-proxy.com/".into()),
            });
    });
    assert_eq!(global_accel_options().mode, MirrorMode::DirectFirst);

    // 2. 新建扩展中心页时自动继承持久化策略与自定义镜像输入框默认值。
    let mkt = vcx.update(|window, cx| {
        cx.new(|cx| MarketplacePageView::new(false, MarketplaceTab::Plugins, window, cx))
    });
    vcx.update(|_, cx| {
        let view = mkt.read(cx);
        assert_eq!(view.mirror_mode, MirrorMode::DirectFirst);
        assert_eq!(
            view.browser_mirror_input.read(cx).value().as_str(),
            "https://gh-proxy.com/"
        );
    });

    // 3. 在设置页点击切换回 `AutoFailover`（gh-proxy.com 全球加速），同步回 PreferencesStore 与宿主。
    vcx.update(|_, cx| {
        NavController::navigate(NavRoute::Settings, cx);
    });
    settle(&mut vcx);

    // 通过点击设置页上的按钮 `set-upd-mirror-auto` 模拟用户操作。
    let btn_bounds = vcx
        .debug_bounds("set-upd-mirror-auto")
        .expect("set-upd-mirror-auto 按钮应已渲染");
    vcx.simulate_click(btn_bounds.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.update(|_, cx| {
        let prefs = cx.global::<PreferencesStore>().snapshot().download_accel;
        assert_eq!(prefs.mode, MirrorMode::AutoFailover);
        assert_eq!(
            prefs.custom_mirror.as_deref(),
            Some("https://gh-proxy.com/")
        );
        assert_eq!(global_accel_options().mode, MirrorMode::AutoFailover);
    });

    // 复位全局状态，避免影响其它并行用例。
    vcx.update(|_, cx| {
        cx.global::<PreferencesStore>()
            .set_download_accel(DownloadAccelerationOptions::default());
    });
}
