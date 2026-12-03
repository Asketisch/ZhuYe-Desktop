//! macOS Dock 徽标设置（非 macOS 为 no-op）。

/// 更新 macOS Dock badge 标签（`None` 清空）；非主线程调用会安全跳过。
pub fn set_dock_badge(label: Option<&str>) {
    #[cfg(target_os = "macos")]
    {
        set_dock_badge_macos(label);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = label;
    }
}

#[cfg(target_os = "macos")]
fn set_dock_badge_macos(label: Option<&str>) {
    use objc2::msg_send_id;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSDockTile;
    use objc2_foundation::{MainThreadMarker, NSString};

    // AppKit 要求主线程调用；无头测试或后台线程安全降级为 no-op。
    let Some(_mtm) = MainThreadMarker::new() else {
        tracing::debug!("[dock] skip setBadgeLabel outside main thread");
        return;
    };

    autoreleasepool(|_| {
        let app_cls = objc2::class!(NSApplication);
        // SAFETY: 上方 MainThreadMarker::new() 已确认处于主线程。
        let app: Option<objc2::rc::Retained<AnyObject>> =
            unsafe { msg_send_id![app_cls, sharedApplication] };
        if let Some(app) = app {
            // SAFETY: NSApplication.dockTile 返回主应用的 NSDockTile。
            let dock_tile: Option<objc2::rc::Retained<NSDockTile>> =
                unsafe { msg_send_id![&app, dockTile] };
            if let Some(tile) = dock_tile {
                let ns_label = label.map(NSString::from_str);
                // SAFETY: setBadgeLabel 接受 Option<&NSString>，传入 None 清空。
                unsafe { tile.setBadgeLabel(ns_label.as_deref()) };
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::set_dock_badge;

    #[test]
    fn set_dock_badge_does_not_panic_on_test_thread() {
        set_dock_badge(Some("3"));
        set_dock_badge(None);
    }
}
