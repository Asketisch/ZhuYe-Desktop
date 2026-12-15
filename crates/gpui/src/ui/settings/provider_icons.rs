//! 供应商与设置页内置矢量图标加载、榜单厂商图标解析与离屏缓存渲染。

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, FontWeight, IntoElement as _, ParentElement as _, RenderImage, Styled as _, div,
    img, px,
};

use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
use crate::theme::{ProviderBadgePalette, ProviderBadgeTone};
use crate::widgets::rasterize_svg_to_render_image;

const SVG_ICON_UNPLUG: &[u8] = include_bytes!("../../../assets/icons/unplug.svg");
const SVG_ICON_PENCIL: &[u8] = include_bytes!("../../../assets/icons/pencil.svg");
const SVG_ICON_LOCK: &[u8] = include_bytes!("../../../assets/icons/lock.svg");
const SVG_ICON_HELP: &[u8] = include_bytes!("../../../assets/icons/help.svg");
const SVG_ICON_BOX: &[u8] = include_bytes!("../../../assets/icons/box.svg");

const SVG_ZHIPU_COLOR: &str = include_str!("../../../assets/providers/zhipu-color.svg");
const SVG_MINIMAX_COLOR: &str = include_str!("../../../assets/providers/minimax-color.svg");
const SVG_DEEPSEEK_COLOR: &str = include_str!("../../../assets/providers/deepseek-color.svg");
const SVG_BAILIAN_COLOR: &str = include_str!("../../../assets/providers/bailian-color.svg");
const SVG_TENCENT_COLOR: &str = include_str!("../../../assets/providers/hunyuan-color.svg");
const SVG_VOLCENGINE_COLOR: &str = include_str!("../../../assets/providers/volcengine-color.svg");
const SVG_STEPFUN_COLOR: &str = include_str!("../../../assets/providers/stepfun-color.svg");
const SVG_SILICONFLOW_COLOR: &str =
    include_str!("../../../assets/providers/siliconcloud-color.svg");
const SVG_GOOGLE_COLOR: &str = include_str!("../../../assets/providers/google-color.svg");
const SVG_GEMINI_COLOR: &str = include_str!("../../../assets/providers/gemini-color.svg");

const SVG_ZAI_MONO: &[u8] = include_bytes!("../../../assets/providers/zai.svg");
const SVG_KIMI_MONO: &[u8] = include_bytes!("../../../assets/providers/kimi.svg");
const SVG_XIAOMI_MONO: &[u8] = include_bytes!("../../../assets/providers/xiaomimimo.svg");
const SVG_OPENAI_MONO: &[u8] = include_bytes!("../../../assets/providers/openai.svg");
const SVG_ANTHROPIC_MONO: &[u8] = include_bytes!("../../../assets/providers/anthropic.svg");
const SVG_XAI_MONO: &[u8] = include_bytes!("../../../assets/providers/xai.svg");
const SVG_OPENROUTER_MONO: &[u8] = include_bytes!("../../../assets/providers/openrouter.svg");
const SVG_OPENCODE_MONO: &[u8] = include_bytes!("../../../assets/providers/opencode.svg");
const SVG_OLLAMA_MONO: &[u8] = include_bytes!("../../../assets/providers/ollama.svg");
const SVG_COPILOT_MONO: &[u8] = include_bytes!("../../../assets/providers/copilot.svg");
const SVG_CURSOR_MONO: &[u8] = include_bytes!("../../../assets/providers/cursor.svg");

/// 榜单厂商图标渲染描述符（供 Canvas 画布与普通 GPUI 元素共享同一套映射规则）。
#[derive(Clone)]
pub enum ProviderBadgeSpec {
    ColorImage {
        key: &'static str,
        image: Arc<RenderImage>,
        needs_light_card: bool,
    },
    MonoSvg {
        key: &'static str,
        svg_bytes: &'static [u8],
    },
    Monogram {
        letter: char,
        tone: ProviderBadgeTone,
    },
}

/// 返回连通性测试（插头）矢量图标。
pub fn ui_icon_unplug() -> Icon {
    Icon::default().data(SVG_ICON_UNPLUG)
}

/// 返回编辑（铅笔）矢量图标。
pub fn ui_icon_pencil() -> Icon {
    Icon::default().data(SVG_ICON_PENCIL)
}

/// 返回锁定（锁）矢量图标。
pub fn ui_icon_lock() -> Icon {
    Icon::default().data(SVG_ICON_LOCK)
}

/// 返回字段说明（问号圆圈）矢量图标。
pub fn ui_icon_help() -> Icon {
    Icon::default().data(SVG_ICON_HELP)
}

/// 返回默认自定义供应商（立方体）矢量图标。
pub fn ui_icon_box() -> Icon {
    Icon::default().data(SVG_ICON_BOX)
}

pub(crate) fn color_svg_catalog() -> &'static HashMap<&'static str, Arc<RenderImage>> {
    static CACHE: OnceLock<HashMap<&'static str, Arc<RenderImage>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let specs: [(&'static str, &'static str); 10] = [
            ("zhipu", SVG_ZHIPU_COLOR),
            ("minimax", SVG_MINIMAX_COLOR),
            ("deepseek", SVG_DEEPSEEK_COLOR),
            ("bailian", SVG_BAILIAN_COLOR),
            ("tencent", SVG_TENCENT_COLOR),
            ("volcengine", SVG_VOLCENGINE_COLOR),
            ("stepfun", SVG_STEPFUN_COLOR),
            ("siliconflow", SVG_SILICONFLOW_COLOR),
            ("google", SVG_GOOGLE_COLOR),
            ("gemini", SVG_GEMINI_COLOR),
        ];
        let mut out = HashMap::new();
        for (key, xml) in specs {
            let normalized = xml
                .replace("height=\"1em\"", "height=\"24\"")
                .replace("width=\"1em\"", "width=\"24\"");
            if let Ok((image, _, _)) = rasterize_svg_to_render_image(&normalized, 2.5) {
                out.insert(key, image);
            }
        }
        out
    })
}

fn mono_svg_for_key(key: &str) -> Option<&'static [u8]> {
    match key {
        "zai" => Some(SVG_ZAI_MONO),
        "kimi" => Some(SVG_KIMI_MONO),
        "xiaomi" => Some(SVG_XIAOMI_MONO),
        "openai" => Some(SVG_OPENAI_MONO),
        "anthropic" => Some(SVG_ANTHROPIC_MONO),
        "xai" => Some(SVG_XAI_MONO),
        "openrouter" => Some(SVG_OPENROUTER_MONO),
        "opencode" => Some(SVG_OPENCODE_MONO),
        "ollama" => Some(SVG_OLLAMA_MONO),
        "copilot" => Some(SVG_COPILOT_MONO),
        "cursor" => Some(SVG_CURSOR_MONO),
        _ => None,
    }
}

/// 渲染供应商左侧品牌小标（彩色品牌标走离屏缓存，单色标跟随主题前景色）。
pub fn render_provider_avatar(icon_key: &str, size: f32, t: &ZhuyeTheme) -> AnyElement {
    let radius = px((size * 0.24).max(RADIUS_XS));
    let inner = px((size * 0.72).max(12.0));
    let pal = ProviderBadgePalette::from_theme(t);

    if let Some(render_image) = color_svg_catalog().get(icon_key).cloned() {
        let needs_light_card = !matches!(icon_key, "minimax" | "tencent");
        return div()
            .w(px(size))
            .h(px(size))
            .rounded(radius)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(if needs_light_card {
                pal.light_card_bg
            } else {
                t.surface_2
            })
            .child(img(render_image).w(inner).h(inner))
            .into_any_element();
    }

    if let Some(mono) = mono_svg_for_key(icon_key) {
        let chip_bg = if icon_key == "openrouter" {
            t.ok_bg
        } else {
            t.surface_2
        };
        let chip_fg = if icon_key == "openrouter" { t.ok } else { t.fg };
        return div()
            .w(px(size))
            .h(px(size))
            .rounded(radius)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(chip_bg)
            .border_1()
            .border_color(t.line)
            .child(Icon::default().data(mono).size(inner).text_color(chip_fg))
            .into_any_element();
    }

    // 自定义 / 未知供应商回落为立方体图标（对齐设计稿）
    div()
        .w(px(size))
        .h(px(size))
        .rounded(radius)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.surface_2)
        .border_1()
        .border_color(t.line)
        .child(ui_icon_box().size(inner).text_color(t.fg_3))
        .into_any_element()
}

fn resolve_svg_key_for_leaderboard(provider: &str, model_hint: &str) -> Option<&'static str> {
    let p = provider.trim().to_ascii_lowercase();
    let m = model_hint.trim().to_ascii_lowercase();

    if p.contains("google") {
        return Some(if m.contains("gemini") || p.contains("gemini") {
            "gemini"
        } else {
            "google"
        });
    }
    if m.contains("gemini") {
        return Some("gemini");
    }
    if p.contains("openai")
        || m.starts_with("gpt-")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
    {
        return Some("openai");
    }
    if p.contains("anthropic") || m.contains("claude") {
        return Some("anthropic");
    }
    if p.contains("deepseek") || m.contains("deepseek") {
        return Some("deepseek");
    }
    if p.contains("alibaba") || p.contains("qwen") || p.contains("bailian") || m.contains("qwen") {
        return Some("bailian");
    }
    if p.contains("zhipu") || p.contains("bigmodel") || m.starts_with("glm-") {
        return Some("zhipu");
    }
    if p.contains("z.ai") || p == "zai" {
        return Some("zai");
    }
    if p.contains("moonshot") || p.contains("kimi") || m.contains("kimi") {
        return Some("kimi");
    }
    if p.contains("minimax") || m.contains("minimax") {
        return Some("minimax");
    }
    if p == "xai" || p.contains("x.ai") || m.contains("grok") {
        return Some("xai");
    }
    if p.contains("tencent") || p.contains("hunyuan") || m.starts_with("hy4") {
        return Some("tencent");
    }
    if p.contains("xiaomi") || m.contains("mimo") {
        return Some("xiaomi");
    }
    if p.contains("stepfun") || m.starts_with("step ") || m.starts_with("step-") {
        return Some("stepfun");
    }
    if p.contains("bytedance") || p.contains("volcengine") || m.contains("seed") {
        return Some("volcengine");
    }
    if p.contains("silicon") {
        return Some("siliconflow");
    }
    if p.contains("cursor") {
        return Some("cursor");
    }
    if p.contains("openrouter") {
        return Some("openrouter");
    }
    if p.contains("copilot") {
        return Some("copilot");
    }
    if p.contains("ollama") {
        return Some("ollama");
    }
    None
}

fn monogram_for_provider(provider: &str, model_hint: &str) -> (char, ProviderBadgeTone) {
    let p = provider.trim().to_ascii_lowercase();
    let m = model_hint.trim().to_ascii_lowercase();

    if p == "meta" || p == "muse" || m.starts_with("muse") || m.contains("llama") {
        return ('M', ProviderBadgeTone::MetaBlue);
    }
    if p.contains("thinking machines") || m.contains("inkling") {
        return ('T', ProviderBadgeTone::Slate);
    }
    if p.contains("nvidia") {
        return ('N', ProviderBadgeTone::NvidiaGreen);
    }
    if p.contains("mistral") {
        return ('M', ProviderBadgeTone::MistralOrange);
    }
    if p.contains("amazon") || m.contains("nova") {
        return ('A', ProviderBadgeTone::AmazonTeal);
    }
    if p.contains("cohere") {
        return ('C', ProviderBadgeTone::CohereRose);
    }
    if p.contains("baidu") || m.contains("ernie") {
        return ('B', ProviderBadgeTone::BaiduBlue);
    }
    if p.contains("microsoft") {
        return ('M', ProviderBadgeTone::MetaBlue);
    }
    if p.contains("ibm") {
        return ('I', ProviderBadgeTone::Indigo);
    }
    if p.contains("allenai") {
        return ('A', ProviderBadgeTone::AmazonTeal);
    }

    let letter = provider
        .trim()
        .chars()
        .find(|c| c.is_ascii_alphanumeric())
        .or_else(|| {
            model_hint
                .trim()
                .chars()
                .find(|c| c.is_ascii_alphanumeric())
        })
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('?');
    const FALLBACK_TONES: [ProviderBadgeTone; 6] = [
        ProviderBadgeTone::Slate,
        ProviderBadgeTone::Indigo,
        ProviderBadgeTone::AmazonTeal,
        ProviderBadgeTone::MistralOrange,
        ProviderBadgeTone::CohereRose,
        ProviderBadgeTone::MetaBlue,
    ];
    let hash = p
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    (letter, FALLBACK_TONES[hash % FALLBACK_TONES.len()])
}

/// 将榜单模型厂商与名称解析为统一的徽章图标描述符（矢量图或品牌首字母徽章）。
pub fn resolve_provider_badge_spec(provider: &str, model_hint: &str) -> ProviderBadgeSpec {
    if let Some(key) = resolve_svg_key_for_leaderboard(provider, model_hint) {
        if let Some(image) = color_svg_catalog().get(key).cloned() {
            return ProviderBadgeSpec::ColorImage {
                key,
                image,
                needs_light_card: key != "tencent",
            };
        }
        if let Some(svg_bytes) = mono_svg_for_key(key) {
            return ProviderBadgeSpec::MonoSvg { key, svg_bytes };
        }
    }
    let (letter, tone) = monogram_for_provider(provider, model_hint);
    ProviderBadgeSpec::Monogram { letter, tone }
}

/// 渲染榜单专用的圆角厂商徽章元素（供前沿胶囊与 TOP 50 列表行使用）。
pub fn render_leaderboard_provider_icon(
    provider: &str,
    model_hint: &str,
    size: f32,
    t: &ZhuyeTheme,
) -> AnyElement {
    let radius = px((size * 0.25).max(3.0));
    let inner = px((size * 0.72).max(10.0));
    let pal = ProviderBadgePalette::from_theme(t);

    match resolve_provider_badge_spec(provider, model_hint) {
        ProviderBadgeSpec::ColorImage {
            image,
            needs_light_card,
            ..
        } => div()
            .w(px(size))
            .h(px(size))
            .rounded(radius)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(if needs_light_card {
                pal.light_card_bg
            } else {
                t.surface_2
            })
            .border_1()
            .border_color(pal.light_card_border)
            .child(img(image).w(inner).h(inner))
            .into_any_element(),
        ProviderBadgeSpec::MonoSvg { svg_bytes, .. } => div()
            .w(px(size))
            .h(px(size))
            .rounded(radius)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(pal.light_card_bg)
            .border_1()
            .border_color(pal.light_card_border)
            .child(
                Icon::default()
                    .data(svg_bytes)
                    .size(inner)
                    .text_color(pal.light_card_ink),
            )
            .into_any_element(),
        ProviderBadgeSpec::Monogram { letter, tone } => div()
            .w(px(size))
            .h(px(size))
            .rounded(radius)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(pal.tone_fill(tone))
            .text_size(px((size * 0.56).max(9.0)))
            .font_weight(FontWeight::BOLD)
            .text_color(pal.monogram_fg)
            .child(letter.to_string())
            .into_any_element(),
    }
}
