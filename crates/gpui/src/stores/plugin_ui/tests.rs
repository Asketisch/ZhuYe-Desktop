//! 桌面插件前端状态、动态主题与语言覆盖层单元测试。

use std::collections::BTreeMap;

use zhuye_plugin_api::{
    Contributions, DesktopPluginSnapshot, DesktopUiEvent, LoadedLocalePack, LoadedThemePack,
    PluginHealthState, ThemeAppearance, ThemePaletteFile, TrustTier, UiAlign, UiNode, UiTone,
};

use super::PluginUiStore;
use crate::i18n::{Locale, overlay, t};
use crate::theme::{ThemePreference, ThemeState, UiPrefs, rgb_hex};

#[gpui_kit::test]
fn plugin_theme_applies_and_falls_back_on_removal(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
        let mut colors = BTreeMap::new();
        colors.insert("bg".into(), "#2e3440".into());
        colors.insert("accent".into(), "#88c0d0".into());
        let pack = LoadedThemePack {
            full_id: "ext:nord:dark".into(),
            plugin_id: "nord".into(),
            theme_id: "dark".into(),
            label: "Nord".into(),
            palette: ThemePaletteFile {
                name: Some("Nord".into()),
                appearance: ThemeAppearance::Dark,
                font_family: None,
                colors,
            },
        };
        ThemeState::set_plugin_themes(vec![pack], cx);
        ThemeState::set_active_theme_id(Some("ext:nord:dark".into()), cx);
        assert_eq!(ThemeState::current(cx).bg, rgb_hex(0x2e3440));
        assert_eq!(ThemeState::current(cx).accent, rgb_hex(0x88c0d0));

        // 卸载插件主题后自动回退 Warm Graphite。
        ThemeState::set_plugin_themes(vec![], cx);
        assert_eq!(ThemeState::current(cx).bg, rgb_hex(0x1a1a1a));
        assert!(cx.global::<ThemeState>().active_theme_id.is_none());
    });
}

#[test]
fn locale_overlay_overrides_and_restores_cleanly() {
    let mut entries = BTreeMap::new();
    entries.insert("nav.settings".into(), "設定".into());
    entries.insert("ext:demo:hello".into(), "こんにちは".into());
    overlay::set_plugin_locale_packs(vec![LoadedLocalePack {
        plugin_id: "demo".into(),
        code: "ja".into(),
        label: "日本語".into(),
        is_overlay: false,
        entries,
    }]);
    overlay::set_active_locale_code(Some("ja".into()));
    assert_eq!(t("nav.settings", Locale::En), "設定");
    assert_eq!(t("ext:demo:hello", Locale::En), "こんにちは");

    overlay::set_active_locale_code(None);
    overlay::set_plugin_locale_packs(vec![]);
    assert_eq!(t("about.title", Locale::En), "About");
}

#[gpui_kit::test]
fn plugin_ui_store_cleans_stale_state_on_registry_update(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        let store_ent = PluginUiStore::init(cx);
        store_ent.update(cx, |s, cx| {
            s.apply_event(
                DesktopUiEvent::RegistryUpdated {
                    plugins: vec![DesktopPluginSnapshot {
                        plugin_id: "alpha".into(),
                        version: "0.1.0".into(),
                        trust_tier: TrustTier::Community,
                        has_wasm: true,
                        health: PluginHealthState::Dormant,
                        contributes: Contributions::default(),
                        permissions: vec![],
                        granted_permissions: vec![],
                        signature_verified: false,
                        kv_keys: 0,
                        wasm_bytes: 16,
                        exported_interfaces: vec![],
                    }],
                    themes: vec![],
                    locales: vec![],
                },
                cx,
            );
            s.apply_event(
                DesktopUiEvent::ViewRendered {
                    plugin_id: "alpha".into(),
                    view_id: "main".into(),
                    root: UiNode::Column {
                        id: "r".into(),
                        gap: 4.0,
                        padding: 0.0,
                        align: UiAlign::Stretch,
                        children: vec![UiNode::Text {
                            id: "t".into(),
                            text: "hi".into(),
                            tone: UiTone::Default,
                            mono: false,
                        }],
                    },
                },
                cx,
            );
            assert!(s.views.contains_key(&("alpha".into(), "main".into())));
            // 卸载后应自动清除遗留视图状态。
            s.apply_event(
                DesktopUiEvent::RegistryUpdated {
                    plugins: vec![],
                    themes: vec![],
                    locales: vec![],
                },
                cx,
            );
            assert!(!s.views.contains_key(&("alpha".into(), "main".into())));
            let hint = zhuye_desktop_host::services::plugins::PluginUiHintInfo {
                plugin: "demo".into(),
                id: "sb".into(),
                slot: "status_bar".into(),
                label: "Demo Status".into(),
                description: None,
                command: Some("/demo".into()),
            };
            s.set_ui_hints(vec![hint.clone()], cx);
            assert_eq!(s.ui_hints_for_slot("status_bar"), vec![hint]);
            assert!(s.ui_hints_for_slot("sidebar_panel").is_empty());
        });
    });
}
