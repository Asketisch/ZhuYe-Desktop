//! 插件驱动桌面 UI 动态显隐与实时热刷新无头集成测试。

use gpui_kit::{TestAppContext, VisualTestContext};
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::plugins::PluginScope;

use crate::app::HostRuntime;
use crate::ui::harness::palette_catalog::{palette_catalog, visible_palette_catalog};
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::tests::{REMOTE_TEST_ENV_SEM, boot_ui_harness};

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
}

struct KmsPluginCleanup {
    rt: HostRuntime,
    _src_dir: tempfile::TempDir,
}

impl Drop for KmsPluginCleanup {
    fn drop(&mut self) {
        let agent = self.rt.agent.clone();
        self.rt.block_on(async move {
            let _ = services::plugins::toggle_plugin(&agent, "kms@inline".into(), false).await;
            let _ =
                services::plugins::uninstall_plugin(&agent, "kms@inline", PluginScope::User).await;
        });
    }
}

#[gpui_kit::test]
async fn plugin_ui_visibility_tracks_install_and_enable_state(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.0), gpui_kit::px(900.0)));

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let _permit = rt
        .block_on(REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire plugin test env semaphore");

    // 1. 洁净初始状态：未安装/未启用 kms 与 remote-connect 时，设置左栏与命令面板均隐藏对应入口
    vcx.update(|_, cx| NavController::navigate(NavRoute::Settings, cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("set-nav-general").is_some(),
        "核心设置导航应始终显示"
    );
    assert!(
        vcx.debug_bounds("set-nav-kms").is_none(),
        "未安装启用 kms 插件时不得显示 KMS 设置导航"
    );
    assert!(
        vcx.debug_bounds("set-nav-remote").is_none(),
        "未启用 remote-connect 插件时不得显示 Remote 设置导航"
    );
    vcx.read(|cx| {
        let full_ids: Vec<&str> = palette_catalog().into_iter().map(|p| p.id).collect();
        assert!(full_ids.contains(&"nav.remote"));
        let visible_ids: Vec<&str> = visible_palette_catalog(cx)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert!(
            !visible_ids.contains(&"nav.remote"),
            "未启用 remote-connect 时命令面板应隐藏 nav.remote"
        );
    });

    // 2. 安装 kms 但先不启用 → 依然不显现 UI
    let tmp = tempfile::tempdir().unwrap();
    let kms_src = tmp.path().join("kms");
    std::fs::create_dir_all(&kms_src).unwrap();
    std::fs::write(
        kms_src.join("plugin.toml"),
        "name = \"kms\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let _cleanup = KmsPluginCleanup {
        rt: rt.clone(),
        _src_dir: tmp,
    };

    rt.block_on(services::plugins::install_plugin_archive(
        &rt.agent,
        &kms_src,
        "inline",
        PluginScope::User,
        false,
    ))
    .expect("install kms disabled");
    vcx.update(|_, cx| ShellActions::sync_active_plugins(cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("set-nav-kms").is_none(),
        "已安装但未启用 kms 时仍不得显示 KMS 设置导航"
    );

    // 3. 启用 kms 与 remote-connect 并同步状态 → 设置左栏、KmsPanelView 与命令面板实时显现
    rt.block_on(services::plugins::toggle_plugin(
        &rt.agent,
        "kms@inline".into(),
        true,
    ))
    .expect("enable kms");
    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    vcx.update(|_, cx| ShellActions::sync_active_plugins(cx));
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("set-nav-kms").is_some(),
        "启用 kms 插件后应立即显现 KMS 设置导航"
    );
    assert!(
        vcx.debug_bounds("set-nav-remote").is_some(),
        "启用 remote-connect 后应立即显现 Remote 设置导航"
    );
    vcx.read(|cx| {
        let visible_ids: Vec<&str> = visible_palette_catalog(cx)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert!(
            visible_ids.contains(&"nav.remote"),
            "启用 remote-connect 后命令面板应显现 nav.remote"
        );
    });

    vcx.update(|_, cx| NavController::open_settings_tab("kms", cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("kms-scroll").is_some(),
        "启用 kms 后应可正常打开并挂载 KmsPanelView"
    );

    // 4. 停用 kms → 入口立即消失，且自动退回通用设置不残留 KMS 面板
    rt.block_on(services::plugins::toggle_plugin(
        &rt.agent,
        "kms@inline".into(),
        false,
    ))
    .expect("disable kms");
    vcx.update(|_, cx| ShellActions::sync_active_plugins(cx));
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("set-nav-kms").is_none(),
        "停用 kms 后应立即隐藏导航项"
    );
    assert!(
        vcx.debug_bounds("kms-scroll").is_none(),
        "停用 kms 后应安全退出 KMS 面板内容"
    );
}
