//! 扩展中心「插件」页签（Bundled + `user_config` 表单）与斜杠命令整合无头 UI 测试。

use gpui_kit::{TestAppContext, VisualTestContext};
use zhuye_desktop_host::domain::download_mirrors::MirrorMode;
use zhuye_desktop_host::services::plugins::{
    LfmModelPreset, OfficialPluginCatalogSnapshot, OfficialPluginEntry, PluginCommandInfo,
};
use zhuye_protocol::ThinkingDeltaKind;

use crate::i18n::{I18nState, Locale};
use crate::ui::conversation::message_rows::{ThinkingRenderOpts, render_thinking_block};
use crate::ui::input::slash_popup::filter_slash_suggestions;
use crate::ui::knowledge::MarketplaceTab;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::primitives::{theme, tr};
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
        "marketplace.runtimeNeedsQuota",
        "marketplace.runtimeNeedsQuotaTip",
        "marketplace.runtimeNeedsApiKey",
        "marketplace.runtimeNeedsApiKeyTip",
        "marketplace.runtimeAwaitingSession",
        "marketplace.runtimeAwaitingSessionTip",
        "marketplace.runtimeStandby",
        "marketplace.runtimeStandbyTip",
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
        "browser.cefOptionalHint",
        "browser.devtools",
        "browser.switchEngine",
        "marketplace.browserExtTitle",
        "marketplace.browserExtDesc",
        "marketplace.browserStatusBuiltInOsr",
        "marketplace.browserStatusReadyOsr",
        "marketplace.browserStatusNotInstalled",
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
        "common.browse",
        "chat.thinkingKindSummary",
        "chat.thinkingKindRaw",
        "permissions.phToolGlob",
        "permissions.phResourceGlob",
        "settings.behavior.astCard",
        "settings.behavior.astDesc",
        "marketplace.installArchive",
        "marketplace.selectPluginArchive",
        "marketplace.mktNamePh",
        "marketplace.mktTargetPh",
        "marketplace.addMktTitle",
        "marketplace.refreshAllMkt",
        "marketplace.discoverGithub",
        "marketplace.addMktBtn",
        "marketplace.discoveredTitle",
        "marketplace.connectMktBtn",
        "marketplace.officialPluginsTitle",
        "marketplace.officialPluginsDesc",
        "marketplace.officialFallbackWarn",
        "marketplace.updateReady",
        "marketplace.installedLabel",
        "marketplace.unsupportedArch",
        "marketplace.missingInRelease",
        "marketplace.missingInReleaseHint",
        "marketplace.unsupportedArchHint",
        "marketplace.flatBinLayout",
        "marketplace.hostBinMismatch",
        "marketplace.downloadingShort",
        "marketplace.updateBtn",
        "marketplace.reinstallBtn",
        "marketplace.downloadInstallBtn",
        "marketplace.officialInstalledToast",
        "marketplace.mirrorAuto",
        "marketplace.mirrorDirect",
        "marketplace.mirrorCustom",
        "marketplace.distillModelTitle",
        "marketplace.downloadAndBindModel",
        "marketplace.modelBoundDone",
        "marketplace.preparingDownload",
        "marketplace.downloadingDetail",
        "marketplace.downloadingPct",
        "marketplace.csTitle",
        "marketplace.csDesc",
        "marketplace.csInstalledEnabled",
        "marketplace.csInstalledDisabled",
        "marketplace.csNotInstalled",
        "marketplace.csModeRemote",
        "marketplace.csModeLocal",
        "marketplace.csModeDegraded",
        "marketplace.csShimBinary",
        "marketplace.csShimDesktopCli",
        "marketplace.csShimSourceBuild",
        "marketplace.csShimMissing",
        "marketplace.csInstallBtn",
        "marketplace.csReinstallBtn",
        "marketplace.csInstallingBtn",
        "marketplace.csBindCoidxBtn",
        "marketplace.csConfigBtn",
        "marketplace.csPickCoidxPrompt",
        "marketplace.csRemoteTarget",
        "marketplace.csLocalTarget",
        "marketplace.csIndexDirLabel",
        "marketplace.csInstalledToast",
        "marketplace.csBoundToast",
        "marketplace.pluginProfileTitle",
        "marketplace.pluginProfileDesc",
        "marketplace.profileStandard",
        "marketplace.profilePure",
        "marketplace.pluginCapSummary",
        "marketplace.pluginProfileSaved",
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
                v.plugin_profile,
                zhuye_desktop_host::services::plugins::PluginProfile::Standard
            );
            assert!(
                v.plugin_caps
                    .as_ref()
                    .is_some_and(|c| c.profile == "standard" && !c.active_plugins.is_empty()),
                "Plugins 页应同步加载 Standard 预设实时能力快照"
            );
            assert_eq!(
                v.bundled_plugins.len(),
                23,
                "Plugins 页应加载全部 23 个客户端内置门控与运行时插件，actual={:?}",
                v.bundled_plugins
                    .iter()
                    .map(|b| b.name.as_str())
                    .collect::<Vec<_>>()
            );
            for expected in ["plan-mode", "goal-mode", "smart-prompt"] {
                assert!(
                    v.bundled_plugins
                        .iter()
                        .any(|b| b.name == expected && b.enabled),
                    "新增默认内嵌插件 {expected} 应出现在内置列表且默认启用"
                );
            }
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

    // 验证官方二进制插件清单卡 + GGUF 预设切换 + Marketplaces 页签渲染零恐慌。
    vcx.update(|_, cx| {
        mkt_view.update(cx, |v, cx| {
            v.mirror_mode = MirrorMode::DirectFirst;
            v.release_state.selected_lfm_quant = "Q5_K_M".into();
            v.release_state.lfm_presets = vec![LfmModelPreset {
                quant: "Q4_0".into(),
                filename: "LFM2.5-350M-Q4_0.gguf".into(),
                approx_size_mib: 220,
                description: "Recommended balanced quantization".into(),
            }];
            v.release_state.catalog = Some(OfficialPluginCatalogSnapshot {
                repo: "Asketisch/ZhuYe-Plugins".into(),
                release_tag: "catalog".into(),
                resolved_mirror: Some("direct".into()),
                target_triple: Some("aarch64-pc-windows-msvc".into()),
                remote_reachable: true,
                remote_error: None,
                items: vec![
                    OfficialPluginEntry {
                        name: "kms".into(),
                        description: "Knowledge management service".into(),
                        capabilities: "MCP + /kms".into(),
                        latest_version: "0.1.0".into(),
                        release_tag: "latest".into(),
                        installed_id: None,
                        installed_version: None,
                        installed_enabled: false,
                        update_available: false,
                        target_triple: Some("aarch64-pc-windows-msvc".into()),
                        platform_supported: true,
                        missing_in_release: false,
                        targets: vec![
                            "aarch64-apple-darwin".into(),
                            "x86_64-pc-windows-msvc".into(),
                            "aarch64-pc-windows-msvc".into(),
                        ],
                        available_targets: vec![
                            "aarch64-apple-darwin".into(),
                            "x86_64-pc-windows-msvc".into(),
                            "aarch64-pc-windows-msvc".into(),
                        ],
                        archive_format: Some("zip".into()),
                        selected_asset: Some(
                            "zhuye-plugin-kms-0.1.0-aarch64-pc-windows-msvc.zip".into(),
                        ),
                        sha256: Some("deadbeef".into()),
                        requires_model: false,
                    },
                    OfficialPluginEntry {
                        name: "shell".into(),
                        description: "Cross-platform shell service".into(),
                        capabilities: "MCP + /shell".into(),
                        latest_version: "0.1.0".into(),
                        release_tag: "latest".into(),
                        installed_id: None,
                        installed_version: None,
                        installed_enabled: false,
                        update_available: false,
                        target_triple: Some("aarch64-pc-windows-msvc".into()),
                        platform_supported: true,
                        missing_in_release: true,
                        targets: vec![
                            "x86_64-pc-windows-msvc".into(),
                            "aarch64-pc-windows-msvc".into(),
                        ],
                        available_targets: vec!["x86_64-pc-windows-msvc".into()],
                        archive_format: None,
                        selected_asset: None,
                        sha256: None,
                        requires_model: false,
                    },
                    OfficialPluginEntry {
                        name: "memory-distill".into(),
                        description: "Local GGUF distillation".into(),
                        capabilities: "MCP + TurnSettled".into(),
                        latest_version: "0.1.0".into(),
                        release_tag: "latest".into(),
                        installed_id: None,
                        installed_version: None,
                        installed_enabled: false,
                        update_available: false,
                        target_triple: Some("aarch64-pc-windows-msvc".into()),
                        platform_supported: false,
                        missing_in_release: false,
                        targets: vec![
                            "aarch64-apple-darwin".into(),
                            "x86_64-pc-windows-msvc".into(),
                        ],
                        available_targets: vec![
                            "aarch64-apple-darwin".into(),
                            "x86_64-pc-windows-msvc".into(),
                        ],
                        archive_format: None,
                        selected_asset: None,
                        sha256: None,
                        requires_model: true,
                    },
                ],
            });
            v.tab = MarketplaceTab::Plugins;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    vcx.update(|_, cx| {
        mkt_view.update(cx, |v, cx| {
            v.tab = MarketplaceTab::Marketplaces;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);
}

#[gpui_kit::test]
async fn prefill_composer_and_thinking_kind_variant_render(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    vcx.update(|_, cx| {
        NavController::open_chat_with_prefill("Explain plugin wiring", cx);
        let first = NavController::take_pending_composer_prefill(cx);
        let second = NavController::take_pending_composer_prefill(cx);
        assert_eq!(first.as_deref(), Some("Explain plugin wiring"));
        assert_eq!(second, None);
    });

    vcx.update(|_, cx| {
        let t = theme(cx);
        for (idx, kind) in [
            ThinkingDeltaKind::Summary,
            ThinkingDeltaKind::Raw,
            ThinkingDeltaKind::Unknown,
        ]
        .into_iter()
        .enumerate()
        {
            let _el = render_thinking_block(
                format!("tk-{idx}"),
                "Reasoning step...",
                ThinkingRenderOpts {
                    expanded: true,
                    streaming: false,
                    variant: kind,
                    started_at: Some(100),
                    ended_at: Some(450),
                    theme: &t,
                },
                cx,
                |_, _| {},
            );
        }
    });
    draw_and_settle(&mut vcx);
}

#[gpui_kit::test]
async fn code_search_card_renders_all_modes_cleanly(cx: &mut TestAppContext) {
    use super::code_search_card::{CodeSearchCardHandlers, render_code_search_card};
    use std::rc::Rc;
    use zhuye_desktop_host::services::plugins::CodeSearchStatusSnapshot;

    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    let snapshots = [
        CodeSearchStatusSnapshot {
            version: "0.1.0".into(),
            index_dir: "/tmp/idx".into(),
            shim_mode: Some("desktop-cli".into()),
            shim_ready: true,
            effective_mode: "degraded".into(),
            status_message: "coidx missing".into(),
            ..Default::default()
        },
        CodeSearchStatusSnapshot {
            version: "0.1.0".into(),
            installed_id: Some("code-search@inline".into()),
            installed_version: Some("0.1.0".into()),
            enabled: true,
            shim_mode: Some("binary".into()),
            shim_path: Some("/tmp/zhuye-code-search-server".into()),
            shim_ready: true,
            effective_mode: "local".into(),
            index_dir: "/tmp/idx".into(),
            coidx_mcp_path: Some("/usr/local/bin/coidx-mcp-server".into()),
            status_message: "Local coidx ready".into(),
            ..Default::default()
        },
        CodeSearchStatusSnapshot {
            version: "0.1.0".into(),
            installed_id: Some("code-search@inline".into()),
            installed_version: Some("0.1.0".into()),
            enabled: true,
            shim_mode: Some("desktop-cli".into()),
            shim_ready: true,
            effective_mode: "remote".into(),
            remote_url: Some("https://coidx.example.com".into()),
            status_message: "Remote HTTP ready".into(),
            ..Default::default()
        },
    ];

    vcx.update(|_, cx| {
        let t = theme(cx);
        let handlers = CodeSearchCardHandlers {
            on_install: Rc::new(|_, _| {}),
            on_bind_coidx: Rc::new(|_, _| {}),
            on_configure: Rc::new(|_, _| {}),
            on_open_chat: Rc::new(|_, _| {}),
        };
        for (idx, snap) in snapshots.iter().enumerate() {
            let _el = render_code_search_card(snap, idx == 2, &t, cx, handlers.clone());
        }
    });
    draw_and_settle(&mut vcx);
}
