//! `remote_connect_card` 在未安装、已安装禁用、已安装启用运行中三种状态下的无崩溃渲染回归测试。

use std::rc::Rc;

use gpui_kit::{TestAppContext, VisualTestContext};
use zhuye_desktop_host::services::plugins::RemoteConnectStatusSnapshot;

use super::remote_connect_card::{RemoteConnectCardHandlers, render_remote_connect_card};
use crate::ui::primitives::theme;
use crate::ui::tests::boot_ui_harness;

#[gpui_kit::test]
async fn remote_connect_card_renders_all_states_cleanly(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    let snapshots = [
        RemoteConnectStatusSnapshot {
            version: "0.1.27".into(),
            description: "Remote Tailscale & SSH".into(),
            capabilities: "Tailscale P2P · SSH Remote · Local CLI".into(),
            installed_id: None,
            installed_version: None,
            enabled: false,
            install_path: None,
            sidecar_running: false,
            sidecar_bin_path: None,
            status_port: None,
            target_triple: Some("aarch64-apple-darwin".into()),
            platform_supported: true,
            source_build_available: false,
            prebuilt_bin_path: None,
            status_message: "Not installed".into(),
        },
        RemoteConnectStatusSnapshot {
            version: "0.1.27".into(),
            description: "Remote Tailscale & SSH".into(),
            capabilities: "Tailscale P2P · SSH Remote · Local CLI".into(),
            installed_id: Some("remote-connect@inline".into()),
            installed_version: Some("0.1.27".into()),
            enabled: false,
            install_path: Some("/tmp/plugins/remote-connect".into()),
            sidecar_running: false,
            sidecar_bin_path: Some("/tmp/plugins/remote-connect/bin/zhuye-remote-host".into()),
            status_port: None,
            target_triple: Some("aarch64-apple-darwin".into()),
            platform_supported: true,
            source_build_available: true,
            prebuilt_bin_path: Some("/tmp/target/debug/zhuye-remote-host".into()),
            status_message: "Installed (disabled)".into(),
        },
        RemoteConnectStatusSnapshot {
            version: "0.1.27".into(),
            description: "Remote Tailscale & SSH".into(),
            capabilities: "Tailscale P2P · SSH Remote · Local CLI".into(),
            installed_id: Some("remote-connect@inline".into()),
            installed_version: Some("0.1.27".into()),
            enabled: true,
            install_path: Some("/tmp/plugins/remote-connect".into()),
            sidecar_running: true,
            sidecar_bin_path: Some("/tmp/plugins/remote-connect/bin/zhuye-remote-host".into()),
            status_port: Some(4732),
            target_triple: Some("aarch64-apple-darwin".into()),
            platform_supported: true,
            source_build_available: true,
            prebuilt_bin_path: Some("/tmp/target/debug/zhuye-remote-host".into()),
            status_message: "Sidecar active".into(),
        },
    ];

    vcx.update(|_, cx| {
        let t = theme(cx);
        let handlers = RemoteConnectCardHandlers {
            on_install_release: Rc::new(|_, _| {}),
            on_install_local: Rc::new(|_, _| {}),
            on_toggle_enable: Rc::new(|_, _| {}),
            on_configure: Rc::new(|_, _| {}),
            on_open_panel: Rc::new(|_, _| {}),
            on_uninstall: Rc::new(|_, _| {}),
        };
        for (idx, snap) in snapshots.iter().enumerate() {
            let _el = render_remote_connect_card(snap, idx == 1, &t, cx, handlers.clone());
        }
    });
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
}
