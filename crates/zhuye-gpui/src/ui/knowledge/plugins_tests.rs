//! 扩展中心「插件」页签（Bundled + `user_config` 表单）与斜杠命令整合无头 UI 测试。

use gpui_kit::{TestAppContext, VisualTestContext};
use zhuye_desktop_host::services::plugins::PluginCommandInfo;

use crate::i18n::{I18nState, Locale};
use crate::ui::input::slash_popup::filter_slash_suggestions;
use crate::ui::knowledge::MarketplaceTab;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::tr;
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[test]
fn slash_suggestions_merge_builtin_plugin_and_user_commands() {
    let dynamic = vec![
        PluginCommandInfo {
            name: "demo:review".into(),
            description: Some("Review code".into()),
        },
        PluginCommandInfo {
            name: "ship".into(),
            description: Some("Ship build".into()),
        },
    ];
    let all = filter_slash_suggestions("", &dynamic);
    let rev = filter_slash_suggestions("review", &dynamic);
    let ship = filter_slash_suggestions("ship", &dynamic);

    assert!(all.iter().any(|c| c.name == "compact"));
    assert_eq!(rev[0].name, "demo:review");
    assert_eq!(rev[0].category, "slash.pluginCmd");
    assert_eq!(ship[0].name, "ship");
    assert_eq!(ship[0].category, "slash.userCmd");
}

#[gpui_kit::test]
async fn marketplace_plugins_tab_renders_bundled_and_user_config_and_i18n(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    let keys = [
        "marketplace.bundledPluginsTitle",
        "marketplace.installedPluginsTitle",
        "marketplace.runtimeActive",
        "marketplace.runtimeInactive",
        "marketplace.defaultOn",
        "marketplace.defaultOff",
        "marketplace.configure",
        "marketplace.hideConfig",
        "marketplace.saveConfig",
        "marketplace.configSaved",
        "settings.routing.nav",
        "settings.routing.save",
        "settings.behavior.runtimeCard",
        "settings.behavior.toolDefer",
        "settings.behavior.readBeforeEdit",
        "settings.behavior.cacheWarming",
        "settings.behavior.toolResultsPersist",
        "slash.pluginCmd",
        "slash.userCmd",
        "browser.cefInstallingDetail",
        "browser.retryInstall",
        "browser.importOffline",
        "browser.selectOfflineArchive",
        "browser.devtools",
        "browser.switchEngine",
        "marketplace.browserExtTitle",
        "marketplace.browserExtDesc",
        "marketplace.browserStatusReadyOsr",
        "marketplace.browserStatusNotInstalled",
        "marketplace.browserInstallOnline",
        "marketplace.browserImportArchive",
        "marketplace.browserUninstall",
        "marketplace.browserMirrorPh",
        "marketplace.pwTitle",
        "marketplace.pwDesc",
        "marketplace.pwInstalled",
        "marketplace.pwNotInstalled",
        "marketplace.pwSkillReady",
        "marketplace.pwSkillMissing",
        "marketplace.pwInstallBtn",
        "marketplace.pwReinstallBtn",
        "marketplace.pwUninstallBtn",
    ];
    for locale in [Locale::En, Locale::ZhCn] {
        vcx.update(|_, cx| {
            cx.set_global(I18nState { locale });
            for k in keys {
                let text = tr(k, cx);
                assert!(
                    !text.starts_with('['),
                    "missing i18n key {k} for {locale:?}: {text}"
                );
            }
        });
    }

    let host = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().clone());
    vcx.update(|_, cx| NavController::navigate(NavRoute::Marketplace, cx));
    draw_and_settle(&mut vcx);

    let mkt_view = vcx.read(|cx| {
        shell
            .read(cx)
            .marketplace_page
            .clone()
            .expect("marketplace page mounted")
    });
    vcx.update(|_, cx| {
        mkt_view.update(cx, |v, cx| {
            v.tab = MarketplaceTab::Plugins;
            v.refresh(cx);
        });
    });
    // 刷新链路含 skills 扫描与 `node -v` 子进程探测（playwright_cli_status
    // 最长 5s 超时），慢速 Linux CI runner 上固定 10×10ms 预算不足
    // （run 48363746501 实测 bundled_plugins 仍为空）；改用墙钟预算轮询，
    // 就绪即提前退出，快路径不受影响。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        if vcx.read(|cx| !mkt_view.read(cx).bundled_plugins.is_empty()) {
            break;
        }
        draw_and_settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        });
        vcx.run_until_parked();
    }

    vcx.update(|window, cx| {
        let mr_fields = mkt_view.update(cx, |v, cx| {
            assert_eq!(
                v.bundled_plugins.len(),
                20,
                "Plugins 页应加载全部 20 个客户端内置门控与运行时插件，actual={:?}",
                v.bundled_plugins
                    .iter()
                    .map(|b| b.name.as_str())
                    .collect::<Vec<_>>()
            );
            let bw = v
                .bundled_plugins
                .iter()
                .find(|b| b.name == "background-watch")
                .expect("background-watch bundled entry");
            assert!(
                bw.user_config
                    .iter()
                    .any(|f| f.key == "auto_wake_on_finish")
            );
            let mr = v
                .bundled_plugins
                .iter()
                .find(|b| b.name == "model-routing")
                .expect("model-routing bundled entry");
            let fields = mr.user_config.clone();
            v.toggle_plugin_cfg_panel("model-routing".into(), fields.clone(), window, cx);
            v.set_plugin_bool_field("model-routing".into(), "auto_tier".into(), false, cx);
            assert!(v.expanded_plugin_cfg.contains("model-routing"));
            assert_eq!(
                v.plugin_bool_drafts
                    .get(&("model-routing".into(), "auto_tier".into())),
                Some(&false)
            );
            fields
        });
        assert!(!mr_fields.is_empty());
    });
    draw_and_settle(&mut vcx);
}
