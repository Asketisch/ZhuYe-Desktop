//! 标题栏图标资源完备性与跨平台系统窗口控制按钮回归测试。

use gpui_kit::{AssetSource as _, TestAppContext, VisualTestContext, px};

use crate::theme::tokens::TITLEBAR_HEIGHT;
use crate::ui::harness::window_controls::set_window_controls_override_for_test;
use crate::ui::tests::boot_ui_harness;

struct WindowControlsOverrideGuard;

impl WindowControlsOverrideGuard {
    fn set(val: bool) -> Self {
        set_window_controls_override_for_test(Some(val));
        Self
    }
}

impl Drop for WindowControlsOverrideGuard {
    fn drop(&mut self) {
        set_window_controls_override_for_test(None);
    }
}

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[test]
fn all_assets_serves_extended_lucide_and_window_control_icons() {
    let assets = gpui_kit::assets::AllAssets;
    for path in [
        "icons/list-chevrons-up-down.svg",
        "icons/list-chevrons-down-up.svg",
        "icons/download.svg",
        "icons/message-circle-plus.svg",
        "icons/server.svg",
        "icons/lock.svg",
        "icons/corner-down-left.svg",
        "icons/window-minimize.svg",
        "icons/window-maximize.svg",
        "icons/window-restore.svg",
        "icons/window-close.svg",
    ] {
        let bytes = assets
            .load(path)
            .unwrap_or_else(|e| panic!("AllAssets 加载 `{path}` 失败: {e}"))
            .unwrap_or_else(|| panic!("AllAssets 未包含 `{path}`"));
        assert!(!bytes.is_empty(), "SVG `{path}` 内容不应为空");
    }

    for icon in gpui_kit::assets::IconName::ALL {
        let path = icon.path();
        assert!(
            assets.load(&path).ok().flatten().is_some(),
            "AllAssets 应能解析完整目录中的图标 `{path}`"
        );
    }
}

#[gpui_kit::test]
async fn windows_titlebar_renders_right_aligned_caption_controls(cx: &mut TestAppContext) {
    let _guard = WindowControlsOverrideGuard::set(true);
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);

    let settings_b = vcx
        .debug_bounds("titlebar-settings")
        .expect("顶栏右侧应显示设置按钮");
    let group_b = vcx
        .debug_bounds("titlebar-window-controls")
        .expect("Windows/CSD 模式下标题栏右侧应渲染窗口控制按钮组");
    let min_b = vcx
        .debug_bounds("titlebar-win-min")
        .expect("应渲染最小化按钮");
    let max_b = vcx
        .debug_bounds("titlebar-win-max")
        .expect("应渲染最大化/还原按钮");
    let close_b = vcx
        .debug_bounds("titlebar-win-close")
        .expect("应渲染关闭按钮");

    assert!(
        settings_b.right() <= group_b.left(),
        "系统三键组应位于设置按钮右侧: settings={settings_b:?} group={group_b:?}"
    );
    assert!(
        min_b.right() <= max_b.left() && max_b.right() <= close_b.left(),
        "系统三键必须按 最小化 → 最大化 → 关闭 从左到右排列: min={min_b:?} max={max_b:?} close={close_b:?}"
    );
    assert!(
        (close_b.right() - px(1280.0)).abs() <= px(1.0),
        "关闭按钮应紧贴窗口右边缘: close={close_b:?}"
    );
    assert!(
        (close_b.size.height - px(TITLEBAR_HEIGHT)).abs() <= px(1.0),
        "系统三键高度应贴满标题栏: close={close_b:?}"
    );
}

#[gpui_kit::test]
async fn macos_titlebar_omits_windows_caption_controls(cx: &mut TestAppContext) {
    let _guard = WindowControlsOverrideGuard::set(false);
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("titlebar-window-controls").is_none(),
        "macOS/SSD 模式不应渲染右侧 Windows 窗口控制按钮组"
    );
    for id in ["titlebar-win-min", "titlebar-win-max", "titlebar-win-close"] {
        assert!(
            vcx.debug_bounds(id).is_none(),
            "macOS/SSD 模式不应渲染 `{id}`"
        );
    }
    assert!(
        vcx.debug_bounds("titlebar-settings").is_some(),
        "隐藏右侧三键后设置按钮仍应正常显示"
    );
}
