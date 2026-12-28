//! 主题全局状态与 `gpui-component` 主题注入器。

pub mod ctx_palette;
pub mod plugin_theme;
pub mod provider_palette;
pub mod tokens;

use std::sync::Arc;

use gpui_kit::component::{Theme, ThemeMode as ComponentThemeMode};
use gpui_kit::{App, Global, SharedString, Window, WindowAppearance, px};

pub use ctx_palette::{CtxPalette, mix_srgb};
pub use provider_palette::{ProviderBadgePalette, ProviderBadgeTone};
pub use tokens::{
    ActivityBarMode, CompactDensity, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, RADIUS_XS,
    SIDEBAR_WIDTH, TITLEBAR_HEIGHT, TRAFFIC_LIGHT_GUTTER, ThemePreference, UiPrefs, ZhuyeTheme,
    rgb_hex, rgba_u8,
};

/// 挂载在 GPUI `App` 上的主题状态单源。
#[derive(Debug, Clone)]
pub struct ThemeState {
    pub preference: ThemePreference,
    pub semantic: bool,
    pub system_is_dark: bool,
    pub prefs: UiPrefs,
    pub active_theme_id: Option<String>,
    pub registered_themes: Vec<zhuye_plugin_api::LoadedThemePack>,
    pub font_family_override: Option<String>,
    pub tokens: ZhuyeTheme,
    pub tokens_arc: Arc<ZhuyeTheme>,
}

impl Global for ThemeState {}

impl Default for ThemeState {
    fn default() -> Self {
        let prefs = UiPrefs::default();
        let tokens = ZhuyeTheme::from_mode(true, false, &prefs);
        Self {
            preference: ThemePreference::System,
            semantic: false,
            system_is_dark: true,
            prefs,
            active_theme_id: None,
            registered_themes: Vec::new(),
            font_family_override: None,
            tokens,
            tokens_arc: Arc::new(tokens),
        }
    }
}

impl ThemeState {
    /// 判断系统外观是否属于暗色系。
    pub fn appearance_is_dark(appearance: WindowAppearance) -> bool {
        matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        )
    }

    /// 计算当前生效是否为暗色。
    pub fn resolved_is_dark(&self) -> bool {
        match self.preference {
            ThemePreference::Dark => true,
            ThemePreference::Light => false,
            ThemePreference::System => self.system_is_dark,
        }
    }

    /// 重算解析后的 token（若激活社区主题包则在其极性基线上叠加覆写）。
    pub fn recompute(&mut self) {
        let mut dark = self.resolved_is_dark();
        let active_pack = self
            .active_theme_id
            .as_deref()
            .and_then(|id| plugin_theme::find_theme_pack(&self.registered_themes, id));
        if let Some(pack) = active_pack {
            dark = pack.palette.appearance == zhuye_plugin_api::ThemeAppearance::Dark;
        }
        let mut next = ZhuyeTheme::from_mode(dark, self.semantic, &self.prefs);
        if let Some(pack) = active_pack {
            plugin_theme::apply_palette_override(&mut next, &pack.palette);
            self.font_family_override = pack.palette.font_family.clone();
        } else {
            self.font_family_override = None;
        }
        self.tokens = next;
        self.tokens_arc = Arc::new(next);
    }

    /// 读取共享 `Arc<ZhuyeTheme>`（适合需要跨子树共享或避免按值传参复制的场景）。
    pub fn tokens_arc(cx: &App) -> Arc<ZhuyeTheme> {
        cx.try_global::<Self>()
            .map(|s| Arc::clone(&s.tokens_arc))
            .unwrap_or_else(|| Arc::new(Self::default().tokens))
    }

    /// 从任意只读 `App` 上下文读取当前 `ZhuyeTheme`（未初始化时回退默认暗色）。
    pub fn current(cx: &App) -> ZhuyeTheme {
        cx.try_global::<Self>()
            .map(|s| s.tokens)
            .unwrap_or_else(|| Self::default().tokens)
    }

    /// 初始化 `ThemeState` 全局对象并同步到 `gpui-component` `Theme`。
    pub fn init(
        preference: ThemePreference,
        semantic: bool,
        prefs: UiPrefs,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        let appearance = window
            .as_deref()
            .map(|w| w.appearance())
            .unwrap_or_else(|| cx.window_appearance());
        let system_is_dark = Self::appearance_is_dark(appearance);
        let prefs = prefs.normalized();
        let initial_tokens = ZhuyeTheme::from_mode(true, semantic, &UiPrefs::default());
        let mut state = Self {
            preference,
            semantic,
            system_is_dark,
            prefs,
            active_theme_id: None,
            registered_themes: Vec::new(),
            font_family_override: None,
            tokens: initial_tokens,
            tokens_arc: Arc::new(initial_tokens),
        };
        state.recompute();
        let tokens = state.tokens;
        cx.set_global(state);
        apply_tokens_to_gpui(&tokens, window, cx);
    }

    /// 更新主题三态或语义染色并立即刷新所有窗口。
    pub fn set_appearance(
        preference: ThemePreference,
        semantic: bool,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        if !cx.has_global::<Self>() {
            Self::init(preference, semantic, UiPrefs::default(), window, cx);
            return;
        }
        let tokens = {
            let state = cx.global_mut::<Self>();
            state.preference = preference;
            state.semantic = semantic;
            // 修复原因/依据：社区主题会固定极性，用户显式切换明暗/系统偏好时应回到内置主题避免操作失效。
            state.active_theme_id = None;
            if let Some(w) = window.as_deref() {
                state.system_is_dark = Self::appearance_is_dark(w.appearance());
            }
            state.recompute();
            state.tokens
        };
        if let Some(prefs) = cx.try_global::<crate::stores::PreferencesStore>()
            && prefs.snapshot().active_theme_id.is_some()
        {
            prefs.update(|d| d.active_theme_id = None);
        }
        apply_tokens_to_gpui(&tokens, window, cx);
    }

    /// 更新顶层 `UiPrefs`（字号缩放、透明度等）并即时重排。
    pub fn set_prefs(prefs: UiPrefs, cx: &mut App) {
        if !cx.has_global::<Self>() {
            Self::init(ThemePreference::System, false, prefs, None, cx);
            return;
        }
        let tokens = {
            let state = cx.global_mut::<Self>();
            state.prefs = prefs.normalized();
            state.recompute();
            state.tokens
        };
        apply_tokens_to_gpui(&tokens, None, cx);
    }

    /// 系统浅深变化时同步重算（仅 `ThemePreference::System` 真正改变颜色）。
    pub fn sync_system_appearance(window: Option<&mut Window>, cx: &mut App) {
        let appearance = window
            .as_deref()
            .map(|w| w.appearance())
            .unwrap_or_else(|| cx.window_appearance());
        let is_dark = Self::appearance_is_dark(appearance);
        if !cx.has_global::<Self>() {
            Self::init(
                ThemePreference::System,
                false,
                UiPrefs::default(),
                window,
                cx,
            );
            return;
        }
        let updated = {
            let state = cx.global_mut::<Self>();
            if state.system_is_dark == is_dark {
                return;
            }
            state.system_is_dark = is_dark;
            if state.preference != ThemePreference::System {
                return;
            }
            state.recompute();
            state.tokens
        };
        apply_tokens_to_gpui(&updated, window, cx);
    }

    /// 刷新插件注册的主题色板；若当前激活的插件主题已被卸载/停用则自动回退内置 Warm Graphite。
    pub fn set_plugin_themes(packs: Vec<zhuye_plugin_api::LoadedThemePack>, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let (tokens, font_override) = {
            let state = cx.global_mut::<Self>();
            state.registered_themes = packs;
            if let Some(ref active) = state.active_theme_id
                && plugin_theme::find_theme_pack(&state.registered_themes, active).is_none()
            {
                state.active_theme_id = None;
            }
            state.recompute();
            (state.tokens, state.font_family_override.clone())
        };
        apply_tokens_to_gpui_with_font(&tokens, font_override.as_deref(), None, cx);
        cx.refresh_windows();
    }

    /// 读取当前激活的社区主题包 ID（`None` 表示内置暖石墨主题）。
    pub fn active_theme_id(cx: &App) -> Option<String> {
        cx.try_global::<Self>()
            .and_then(|s| s.active_theme_id.clone())
    }

    /// 切换当前激活的社区主题包 ID（传 `None` 立即回到内置暖石墨主题）。
    pub fn set_active_theme_id(theme_id: Option<String>, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let (tokens, font_override) = {
            let state = cx.global_mut::<Self>();
            state.active_theme_id = theme_id;
            state.recompute();
            (state.tokens, state.font_family_override.clone())
        };
        apply_tokens_to_gpui_with_font(&tokens, font_override.as_deref(), None, cx);
        cx.refresh_windows();
    }
}

/// 先切换基础模式再覆写烛夜 Warm Graphite 调色盘（避免被 `apply_config` 覆盖）。
fn apply_tokens_to_gpui(tokens: &ZhuyeTheme, window: Option<&mut Window>, cx: &mut App) {
    let font_override = cx
        .try_global::<ThemeState>()
        .and_then(|s| s.font_family_override.clone());
    apply_tokens_to_gpui_with_font(tokens, font_override.as_deref(), window, cx);
}

fn apply_tokens_to_gpui_with_font(
    tokens: &ZhuyeTheme,
    font_override: Option<&str>,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    let target_mode = if tokens.is_dark {
        ComponentThemeMode::Dark
    } else {
        ComponentThemeMode::Light
    };
    if !cx.has_global::<Theme>() || Theme::global(cx).mode != target_mode {
        Theme::change(target_mode, window, cx);
    }
    Theme::update(cx, |theme| {
        tokens.apply_to_gpui_colors(&mut theme.colors);
        theme.font_size = px(tokens.fs_base);
        theme.mono_font_size = px(tokens.fs_md);
        theme.font_family = SharedString::from(
            font_override
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(".SystemUIFont")
                .to_string(),
        );
        theme.radius = px(RADIUS_SM);
        theme.radius_lg = px(RADIUS_LG);
        theme.shadow = false;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_match_warm_graphite_tokens() {
        let prefs = UiPrefs::default();
        let dark = ZhuyeTheme::from_mode(true, true, &prefs);
        assert_eq!(dark.bg, rgb_hex(0x1a1a1a));
        assert_eq!(dark.accent, rgb_hex(0xe8b46b));
        assert_eq!(dark.ok, rgb_hex(0x9aaa93));

        let light = ZhuyeTheme::from_mode(false, true, &prefs);
        assert_eq!(light.bg, rgb_hex(0xf2f1ee));
        assert_eq!(light.accent, rgb_hex(0x94601d));
        assert_eq!(light.danger, rgb_hex(0x9c5a53));
    }

    #[test]
    fn semantic_off_uses_monochrome_overrides() {
        let prefs = UiPrefs::default();
        let dark_mono = ZhuyeTheme::from_mode(true, false, &prefs);
        assert_eq!(dark_mono.ok, rgb_hex(0x8c8a84));
        assert_eq!(dark_mono.warn, rgb_hex(0x8c8a84));
        assert_eq!(dark_mono.danger, rgb_hex(0x8c8a84));
        assert_eq!(dark_mono.diff_add_fg, rgb_hex(0x3fb950));
        assert_eq!(dark_mono.diff_del_fg, rgb_hex(0xf85149));

        let light_mono = ZhuyeTheme::from_mode(false, false, &prefs);
        assert_eq!(light_mono.ok, rgb_hex(0x6d6b64));
        assert_eq!(light_mono.diff_add_fg, rgb_hex(0x1a7f37));
        assert_eq!(light_mono.diff_del_fg, rgb_hex(0xcf222e));
    }

    #[test]
    fn ui_prefs_normalization_clamps_ranges() {
        let prefs = UiPrefs {
            font_scale: 3.0,
            surface_opacity: 0.1,
            background_image_opacity: -2.0,
            background_image: "   ".into(),
            ..UiPrefs::default()
        }
        .normalized();
        assert!((prefs.font_scale - 1.2).abs() < 1e-6);
        assert!((prefs.surface_opacity - 0.5).abs() < 1e-6);
        assert!((prefs.background_image_opacity - 0.0).abs() < 1e-6);
        assert!(prefs.background_image.is_empty());
    }

    #[gpui_kit::test]
    fn gpui_theme_injects_warm_graphite_colors(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            ThemeState::init(ThemePreference::Dark, true, UiPrefs::default(), None, cx);
            assert_eq!(Theme::global(cx).background, rgb_hex(0x1a1a1a));
            assert_eq!(Theme::global(cx).primary, rgb_hex(0xe8b46b));

            ThemeState::set_appearance(ThemePreference::Light, false, None, cx);
            assert_eq!(Theme::global(cx).background, rgb_hex(0xf2f1ee));
            assert_eq!(Theme::global(cx).danger, rgb_hex(0xcf222e));
            assert_eq!(Theme::global(cx).success, rgb_hex(0x1a7f37));
        });
    }
}
