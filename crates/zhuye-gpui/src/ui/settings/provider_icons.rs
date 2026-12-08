//! 供应商与设置页内置矢量图标加载与离屏缓存渲染。

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, IntoElement as _, ParentElement as _, RenderImage, Styled as _, div, img, px,
};

use crate::theme::tokens::{RADIUS_XS, ZhuyeTheme};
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

fn color_svg_catalog() -> &'static HashMap<&'static str, Arc<RenderImage>> {
    static CACHE: OnceLock<HashMap<&'static str, Arc<RenderImage>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let specs: [(&'static str, &'static str); 9] = [
            ("zhipu", SVG_ZHIPU_COLOR),
            ("minimax", SVG_MINIMAX_COLOR),
            ("deepseek", SVG_DEEPSEEK_COLOR),
            ("bailian", SVG_BAILIAN_COLOR),
            ("tencent", SVG_TENCENT_COLOR),
            ("volcengine", SVG_VOLCENGINE_COLOR),
            ("stepfun", SVG_STEPFUN_COLOR),
            ("siliconflow", SVG_SILICONFLOW_COLOR),
            ("google", SVG_GOOGLE_COLOR),
        ];
        let mut out = HashMap::new();
        for (key, xml) in specs {
            let normalized = xml
                .replace("height=\"1em\"", "height=\"24\"")
                .replace("width=\"1em\"", "width=\"24\"");
            if let Ok((image, _, _)) = rasterize_svg_to_render_image(&normalized, 2.0) {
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

/// 渲染供应商左侧品牌小标（彩色品牌标走 2x 离屏缓存，单色标跟随主题前景色）。
pub fn render_provider_avatar(icon_key: &str, size: f32, t: &ZhuyeTheme) -> AnyElement {
    let radius = px((size * 0.24).max(RADIUS_XS));
    let inner = px((size * 0.72).max(12.0));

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
                t.white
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
