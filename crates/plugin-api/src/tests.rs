//! `plugin-api` 契约、权限、清单校验与 SDUI 防爆单元测试。

use crate::*;

#[test]
fn manifest_rejects_unknown_fields() {
    let raw = r#"
api_version = 1
typo_field = "boom"
"#;
    assert!(parse_desktop_manifest(raw, Some("0.1.3")).is_err());
}

#[test]
fn manifest_parses_full_wasm_declaration() {
    let raw = r#"
api_version = 1
id = "quick-notes"
min_desktop_version = ">=0.1.0"

[[permissions]]
kind = "ui_contribute"

[[permissions]]
kind = "http_egress"
hosts = ["api.example.com", "*.docs.example.com"]

[[activation_events]]
on = "view"
id = "notes"

[wasm]
entry = "./plugin.wasm"
world = "auto"
memory_limit_mb = 256
call_timeout_ms = 5000

[[contributes.themes]]
id = "nord"
label = "Nord"
appearance = "dark"
path = "./themes/nord.toml"

[[contributes.views]]
id = "notes"
title = "Notes"
slot = "dock"
"#;
    let m = parse_desktop_manifest(raw, Some("0.1.3")).expect("valid manifest");
    let wasm = m.wasm.expect("wasm spec");
    // 硬上限钳制至 128 MiB
    assert_eq!(wasm.effective_memory_limit_mb(), MAX_WASM_MEMORY_LIMIT_MB);
    assert_eq!(wasm.effective_call_timeout_ms(), 5_000);
    assert_eq!(m.contributes.themes.len(), 1);
    assert_eq!(m.contributes.views.len(), 1);
}

#[test]
fn manifest_blocks_unsafe_paths_and_old_desktop() {
    let escape = r#"
api_version = 1
[wasm]
entry = "../evil.wasm"
"#;
    assert!(matches!(
        parse_desktop_manifest(escape, Some("0.1.3")),
        Err(ManifestError::UnsafeAssetPath { .. })
    ));

    let too_old = r#"
api_version = 1
min_desktop_version = ">=2.0.0"
"#;
    assert!(matches!(
        parse_desktop_manifest(too_old, Some("0.1.3")),
        Err(ManifestError::DesktopTooOld { .. })
    ));
}

#[test]
fn permission_host_matching_denies_wildcard_star() {
    assert!(!host_pattern_matches("*", "evil.com"));
    assert!(host_pattern_matches("api.github.com", "API.GITHUB.COM"));
    assert!(host_pattern_matches("*.example.com", "sub.example.com"));
    assert!(!host_pattern_matches("*.example.com", "example.com"));

    let granted = PluginPermission::HttpEgress {
        hosts: vec!["*.example.com".into()],
    };
    let ok = PluginPermission::HttpEgress {
        hosts: vec!["api.example.com".into()],
    };
    let bad = PluginPermission::HttpEgress {
        hosts: vec!["evil.org".into()],
    };
    assert!(granted.covers(&ok));
    assert!(!granted.covers(&bad));
    assert_eq!(PluginPermission::SecretsVault.risk_level(), RiskLevel::High);
}

#[test]
fn ui_tree_budget_and_patch_work() {
    let mut root = UiNode::Column {
        id: "root".into(),
        gap: 8.0,
        padding: 12.0,
        align: UiAlign::Stretch,
        children: vec![UiNode::Text {
            id: "t1".into(),
            text: "hello".into(),
            tone: UiTone::Default,
            mono: false,
        }],
    };
    assert!(validate_ui_tree(&root).is_ok());

    apply_ui_patches(
        &mut root,
        &[
            UiPatch::Replace {
                target_id: "t1".into(),
                node: UiNode::Text {
                    id: "t1".into(),
                    text: "world".into(),
                    tone: UiTone::Accent,
                    mono: false,
                },
            },
            UiPatch::AppendChild {
                parent_id: "root".into(),
                node: UiNode::Badge {
                    id: "b1".into(),
                    label: "ok".into(),
                    tone: UiTone::Success,
                },
            },
        ],
    )
    .expect("patches succeed");

    let mut deep = UiNode::Text {
        id: "leaf".into(),
        text: "x".into(),
        tone: UiTone::Default,
        mono: false,
    };
    for i in 0..=MAX_UI_DEPTH {
        deep = UiNode::Column {
            id: format!("d{i}"),
            gap: 0.0,
            padding: 0.0,
            align: UiAlign::Start,
            children: vec![deep],
        };
    }
    assert!(matches!(
        validate_ui_tree(&deep),
        Err(UiBudgetError::TooDeep { .. })
    ));
}

#[test]
fn security_bounds_reject_bad_paths_hosts_and_ui_patches() {
    assert!(!is_safe_rel_asset_path("a\\b.wasm"));
    assert!(!is_safe_rel_asset_path("C:evil.wasm"));
    assert!(!is_safe_rel_asset_path("C:\\evil.wasm"));
    assert!(!host_pattern_matches("*.example.com", ".example.com"));
    assert!(!host_pattern_matches("*.example.com", "a..example.com"));

    let mut root = UiNode::Column {
        id: "root".into(),
        gap: 4.0,
        padding: 4.0,
        align: UiAlign::Start,
        children: vec![UiNode::Text {
            id: "a".into(),
            text: "orig".into(),
            tone: UiTone::Default,
            mono: false,
        }],
    };
    let before = root.clone();
    // 补丁引入重复节点 ID，应失败且保持原树未修改。
    let err = apply_ui_patches(
        &mut root,
        &[UiPatch::AppendChild {
            parent_id: "root".into(),
            node: UiNode::Text {
                id: "a".into(),
                text: "dup".into(),
                tone: UiTone::Default,
                mono: false,
            },
        }],
    );
    assert!(matches!(err, Err(UiBudgetError::DuplicateNodeId { .. })));
    assert_eq!(root, before);

    let nan_node = UiNode::Progress {
        id: "p".into(),
        value: f32::NAN,
        label: None,
    };
    assert!(matches!(
        validate_ui_tree(&nan_node),
        Err(UiBudgetError::NonFiniteNumber)
    ));
}

#[test]
fn table_cell_budget_and_action_payload_limits_are_enforced() {
    // 100 行 × 25 列 = 2500 单元格 > MAX_UI_NODES(2000)，必须拦截。
    let wide_table = UiNode::Table {
        id: "tbl".into(),
        columns: (0..25)
            .map(|i| UiTableColumn {
                key: format!("c{i}"),
                label: format!("C{i}"),
            })
            .collect(),
        rows: (0..100)
            .map(|r| (0..25).map(|c| format!("{r}-{c}")).collect())
            .collect(),
    };
    assert!(matches!(
        validate_ui_tree(&wide_table),
        Err(UiBudgetError::TooManyNodes { .. })
    ));

    // Emit.payload 嵌套超过 MAX_UI_ACTION_PAYLOAD_DEPTH 必须被拒绝。
    let mut deep_val = serde_json::json!(1);
    for _ in 0..=MAX_UI_ACTION_PAYLOAD_DEPTH {
        deep_val = serde_json::json!({ "n": deep_val });
    }
    let deep_btn = UiNode::Button {
        id: "b-deep".into(),
        label: "deep".into(),
        primary: false,
        danger: false,
        disabled: false,
        on_click: UiAction::Emit {
            action_id: "act".into(),
            payload: deep_val,
        },
    };
    assert!(matches!(
        validate_ui_tree(&deep_btn),
        Err(UiBudgetError::TooDeep { .. })
    ));

    // Emit.payload 体积超过 MAX_UI_ACTION_PAYLOAD_BYTES 必须被拒绝。
    let big_btn = UiNode::Button {
        id: "b-big".into(),
        label: "big".into(),
        primary: false,
        danger: false,
        disabled: false,
        on_click: UiAction::Emit {
            action_id: "act".into(),
            payload: serde_json::json!({ "blob": "x".repeat(MAX_UI_ACTION_PAYLOAD_BYTES + 1) }),
        },
    };
    assert!(matches!(
        validate_ui_tree(&big_btn),
        Err(UiBudgetError::PayloadTooLarge { .. })
    ));
}
