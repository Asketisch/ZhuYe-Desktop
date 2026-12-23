//! Tailscale 同账号 P2P 共享工作区、目录浏览弹窗、`gh-proxy` 加速预设与本机 CLI 视图回归测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::domain::download_mirrors::MirrorMode;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::connect::{
    TailscalePeerEndpoint, TailscaleTrustMode, upstream_submodule_version,
};
use zhuye_desktop_host::state::{MinimalAgent, RemoteConfig};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::PreferencesStore;
use crate::ui::harness::tailscale_workspace_dialog::open_tailscale_workspace_dialog;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::{REMOTE_TEST_ENV_SEM, boot_ui_harness};

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    settle(vcx);
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在控件 `{id}`"))
        .center();
    vcx.simulate_mouse_move(pt, None, Modifiers::default());
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

struct MeshUiCleanup {
    rt: HostRuntime,
}

impl Drop for MeshUiCleanup {
    fn drop(&mut self) {
        self.rt.block_on(async {
            let _ = services::sessions::unbind_foreground(&self.rt.agent).await;
            services::connect::clear_foreground_remote(&self.rt.agent);
            services::connect::status_server_stop(&self.rt.agent).await;
            services::connect::set_remote_config(&self.rt.agent, RemoteConfig::default());
        });
    }
}

#[gpui_kit::test]
async fn remote_page_mirror_presets_and_tailscale_trust_policy_persist(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(2200.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let _permit = rt
        .block_on(REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire env permit");
    let _cleanup = MeshUiCleanup { rt: rt.clone() };

    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    vcx.update(|_, cx| NavController::navigate(NavRoute::Remote, cx));
    settle(&mut vcx);

    let remote_ent = vcx.read(|cx| shell.read(cx).remote_page.clone().expect("remote page"));
    // 等待页面异步刷新（Tailscale + Local CLI 状态）完成
    for _ in 0..80 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if vcx.read(|cx| remote_ent.read(cx).local_cli.is_some()) {
            break;
        }
    }

    // 1. 验证 Local CLI 卡片与 submodule 锁定按钮渲染就绪
    assert!(
        vcx.debug_bounds("local-cli-install-btn").is_some(),
        "应渲染本机 CLI 安装/升级按钮"
    );
    assert!(
        vcx.debug_bounds("local-cli-ver-btn").is_some(),
        "应渲染本机 CLI --version 测试按钮"
    );
    let _sub_ver = upstream_submodule_version();

    // 2. 点击 gh-proxy.org 预设与 DirectFirst 策略按钮，验证同步写入 PreferencesStore 与全局下载策略
    click(&mut vcx, "remote-mirror-auto-preset-1");
    vcx.read(|cx| {
        let accel = cx.global::<PreferencesStore>().snapshot().download_accel;
        assert_eq!(
            accel.custom_mirror.as_deref(),
            Some("https://gh-proxy.org/"),
            "预设按钮应写入对应 gh-proxy 前缀"
        );
    });
    click(&mut vcx, "remote-mirror-direct");
    assert_eq!(
        services::download::global_accel_options().mode,
        MirrorMode::DirectFirst,
        "直连模式按钮应同步更新全局下载策略"
    );

    // 3. 验证 Tailscale 同账号策略胶囊切换可持久化至 RemoteConfig
    click(&mut vcx, "mesh-trust-plus");
    assert_eq!(
        rt.agent.remote_config().trust_mode,
        TailscaleTrustMode::SameUserPlusToken
    );
    click(&mut vcx, "mesh-trust-tok");
    assert_eq!(
        rt.agent.remote_config().trust_mode,
        TailscaleTrustMode::TokenOnly
    );
    click(&mut vcx, "mesh-trust-auto");
    assert_eq!(
        rt.agent.remote_config().trust_mode,
        TailscaleTrustMode::SameUserAuto
    );
}

#[gpui_kit::test]
async fn tailscale_peer_dialog_and_sidebar_entries_open_ts_workspace(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(1200.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let _permit = rt
        .block_on(REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire env permit");
    let _cleanup = MeshUiCleanup { rt: rt.clone() };

    // 1. 验证未安装扩展时侧栏 `+` 菜单与 Composer 选择器均隐藏远程入口，安装后才暴露。
    click(&mut vcx, "sb-ws-add");
    assert!(
        vcx.debug_bounds("sb-ws-add-ts").is_none(),
        "未安装扩展时侧栏不得暴露 Tailscale 入口"
    );
    click(&mut vcx, "sb-ws-add");
    click(&mut vcx, "top-ws-pill");
    assert!(
        vcx.debug_bounds("ws-__ts_peer__").is_none(),
        "未安装扩展时工作区选择器不得暴露 Tailscale 入口"
    );
    click(&mut vcx, "top-ws-pill");

    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    click(&mut vcx, "sb-ws-add");
    assert!(
        vcx.debug_bounds("sb-ws-add-ts").is_some(),
        "侧栏添加工作区菜单应包含 Tailscale 入口"
    );
    // 再点一次关闭侧栏弹出菜单，避免遮挡后续点击
    click(&mut vcx, "sb-ws-add");
    click(&mut vcx, "top-ws-pill");
    assert!(
        vcx.debug_bounds("ws-__ts_peer__").is_some(),
        "Composer 工作区选择器应包含 Tailscale 入口"
    );
    click(&mut vcx, "top-ws-pill");

    // 2. 启动对端 MinimalAgent Tailscale P2P 回环服务，验证浏览弹窗与 ts:<node_id> 打开闭环
    let peer_ws = tempfile::tempdir().expect("peer ws");
    std::fs::create_dir_all(peer_ws.path().join("src")).unwrap();
    let peer_agent = MinimalAgent::new_empty_isolated();
    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&peer_agent);
    peer_agent.set_workspace(peer_ws.path().to_path_buf());
    peer_agent.set_remote_config(RemoteConfig {
        port: 0,
        auto_start_daemon: false,
        auth_token: Some("ui-ts-tok".into()),
        share_workspaces: true,
        allow_remote_write: true,
        ..RemoteConfig::default()
    });
    let port = rt
        .block_on(services::connect::status_server_start(&peer_agent, Some(0)))
        .expect("start loopback tailscale server");
    let ep = TailscalePeerEndpoint {
        node_id: "node-ui-peer".to_string(),
        display_name: "mac-studio.tailnet.ts.net".to_string(),
        base_url: format!("http://127.0.0.1:{port}"),
        dns_name: "mac-studio.tailnet.ts.net".to_string(),
        owner_login: "alice@github".to_string(),
        auth_token: Some("ui-ts-tok".to_string()),
    };

    let dlg =
        vcx.update(|window, cx| open_tailscale_workspace_dialog(Some(ep.clone()), window, cx));
    settle(&mut vcx);

    for _ in 0..80 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if vcx.read(|cx| dlg.read(cx).is_ready()) {
            break;
        }
    }
    let dlg_err = vcx.read(|cx| dlg.read(cx).error_text());
    assert!(
        vcx.read(|cx| dlg.read(cx).is_ready()),
        "Tailscale 对端目录浏览器应加载就绪 (err={dlg_err:?})"
    );
    assert!(
        vcx.debug_bounds("ts-dlg-open").is_some(),
        "应展示 Tailscale 对端浏览打开按钮"
    );
    // 无 path 的浏览结果只列共享工作区根目录（未选中可打开目录），须先点选对端共享目录。
    assert!(
        vcx.debug_bounds("ts-dlg-dir-0").is_some(),
        "对端浏览应列出已共享工作区根目录"
    );
    click(&mut vcx, "ts-dlg-dir-0");
    for _ in 0..80 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if vcx.read(|cx| {
            let st = dlg.read(cx);
            st.is_ready() && !st.current_path_text(cx).trim().is_empty()
        }) {
            break;
        }
    }
    let selected_path = vcx.read(|cx| dlg.read(cx).current_path_text(cx));
    assert!(
        !selected_path.trim().is_empty(),
        "点选共享工作区根目录后应显示所选目录路径"
    );
    click(&mut vcx, "ts-dlg-open");

    for _ in 0..80 {
        rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(15)).await });
        settle(&mut vcx);
        if rt.agent.is_foreground_remote() {
            break;
        }
    }
    let fg = rt.agent.foreground_remote_workspace();
    assert!(
        matches!(fg.as_ref(), Some((host, _)) if host == "ts:node-ui-peer"),
        "点击打开后前台远程工作区应切换至 ts:node-ui-peer，实际: {fg:?}"
    );
    rt.block_on(zhuye_desktop_host::remote_ext::stop_sidecar(&peer_agent));
    let _ = shell;
}
