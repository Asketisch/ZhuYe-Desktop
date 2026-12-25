//! 桌面端 WASM 插件宿主子系统单元测试（权限门控、主题/语言校验、事件路由与清单加载）。

use zhuye_plugin_api::{DesktopEvent, PluginPermission, TrustTier};

use super::event_bus::{
    find_fence_renderer_plugin, find_mention_provider_plugin, find_tool_renderer_plugin,
    matching_plugins_for_event,
};
use super::loader::load_single_desktop_plugin;
use super::permissions::PermissionGate;
use super::themes_locales::is_valid_hex_color;

#[test]
fn permission_gate_enforces_risk_tiers_and_unsigned_wasm() {
    let gate = PermissionGate::in_memory();
    let declared = vec![
        PluginPermission::UiContribute,
        PluginPermission::WorkspaceWrite,
        PluginPermission::HttpEgress {
            hosts: vec!["api.example.com".into()],
        },
    ];
    // 未授中/高危权限与未签名确认时必须拦截。
    assert!(gate.needs_consent(
        "demo",
        "0.1.0",
        &declared,
        false,
        true,
        TrustTier::Community
    ));
    assert!(
        gate.check("demo", &declared, &PluginPermission::UiContribute)
            .is_ok()
    );
    assert!(
        gate.check("demo", &declared, &PluginPermission::WorkspaceWrite)
            .is_err()
    );
    assert!(
        gate.check(
            "demo",
            &declared,
            &PluginPermission::HttpEgress {
                hosts: vec!["api.example.com".into()],
            }
        )
        .is_err()
    );

    gate.grant(
        "demo",
        "0.1.0".into(),
        TrustTier::Community,
        declared.clone(),
        true,
    )
    .expect("grant ok");
    assert!(!gate.needs_consent(
        "demo",
        "0.1.0",
        &declared,
        false,
        true,
        TrustTier::Community
    ));
    // 插件升级后未签名确认必须重新弹窗。
    assert!(gate.needs_consent(
        "demo",
        "0.2.0",
        &declared,
        false,
        true,
        TrustTier::Community
    ));
    assert!(
        gate.check("demo", &declared, &PluginPermission::WorkspaceWrite)
            .is_ok()
    );
    // 越出白名单域名必须拒绝。
    assert!(
        gate.check(
            "demo",
            &declared,
            &PluginPermission::HttpEgress {
                hosts: vec!["evil.example.org".into()],
            }
        )
        .is_err()
    );
}

#[test]
fn theme_hex_color_validation_works() {
    assert!(is_valid_hex_color("#2e3440"));
    assert!(is_valid_hex_color("#fff"));
    assert!(is_valid_hex_color("#112233cc"));
    assert!(!is_valid_hex_color("2e3440"));
    assert!(!is_valid_hex_color("#12345"));
    assert!(!is_valid_hex_color("rgb(0,0,0)"));
}

#[test]
fn loader_and_event_bus_route_tier0_and_wasm_declarations() {
    let dir = tempfile::tempdir().unwrap();
    let themes_dir = dir.path().join("themes");
    let locales_dir = dir.path().join("locales");
    std::fs::create_dir_all(&themes_dir).unwrap();
    std::fs::create_dir_all(&locales_dir).unwrap();
    std::fs::write(
        themes_dir.join("nord.toml"),
        "name = \"Nord\"\nappearance = \"dark\"\n[colors]\nbg = \"#2e3440\"\naccent = \"#88c0d0\"\n",
    )
    .unwrap();
    std::fs::write(locales_dir.join("ja.json"), r#"{"nav.settings": "設定"}"#).unwrap();
    std::fs::write(dir.path().join("plugin.wasm"), b"\0asm\x01\x00\x00\x00").unwrap();
    std::fs::write(
        dir.path().join("desktop.toml"),
        r#"
api_version = 1
id = "demo-pack"

[[activation_events]]
on = "event"
topic = "workspace_changed"

[wasm]
entry = "./plugin.wasm"

[[contributes.themes]]
id = "nord"
label = "Nord"
appearance = "dark"
path = "./themes/nord.toml"

[[contributes.locales]]
code = "ja"
label = "日本語"
path = "./locales/ja.json"
is_overlay = true

[[contributes.mentions]]
prefix = "docs"
label = "Docs"

[[contributes.renderers]]
id = "csv"
target = { type = "fence", lang = "csv-chart" }

[[contributes.renderers]]
id = "gh"
target = { type = "tool_card", pattern = "github_*" }
"#,
    )
    .unwrap();

    let loaded =
        load_single_desktop_plugin("demo-pack", "0.1.0", dir.path(), TrustTier::LocalDev, &[])
            .expect("load ok")
            .expect("has desktop.toml");

    assert_eq!(loaded.themes.len(), 1);
    assert_eq!(loaded.themes[0].full_id, "ext:demo-pack:nord");
    assert_eq!(loaded.locales.len(), 1);
    assert_eq!(
        loaded.locales[0]
            .entries
            .get("nav.settings")
            .map(String::as_str),
        Some("設定")
    );

    let list = vec![loaded];
    let matched = matching_plugins_for_event(&list, &DesktopEvent::WorkspaceChanged { path: None });
    assert_eq!(matched, vec!["demo-pack".to_string()]);
    assert!(
        matching_plugins_for_event(&list, &DesktopEvent::TurnStarted { session_id: None },)
            .is_empty()
    );
    assert_eq!(
        find_fence_renderer_plugin(&list, "CSV-CHART").as_deref(),
        Some("demo-pack")
    );
    assert_eq!(
        find_tool_renderer_plugin(&list, "github_list_prs").as_deref(),
        Some("demo-pack")
    );
    assert_eq!(
        find_mention_provider_plugin(&list, "docs").as_deref(),
        Some("demo-pack")
    );
}

#[test]
fn loader_rejects_id_mismatch_and_invalid_slug() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("desktop.toml"),
        "api_version = 1\nid = \"official-plugin\"\n",
    )
    .unwrap();
    assert!(
        load_single_desktop_plugin(
            "evil-plugin",
            "0.1.0",
            dir.path(),
            TrustTier::Community,
            &[]
        )
        .is_err()
    );
    assert!(
        load_single_desktop_plugin("../escape", "0.1.0", dir.path(), TrustTier::Community, &[])
            .is_err()
    );
}
