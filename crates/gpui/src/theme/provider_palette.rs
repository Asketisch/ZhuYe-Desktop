//! 厂商徽章与首字母圆角标签调色盘（收敛无 SVG 厂商品牌色与深浅主题亮卡反色令牌）。

use gpui_kit::Hsla;

use crate::theme::tokens::{ZhuyeTheme, rgb_hex};

/// 榜单与模型列表无矢量图标厂商的首字母圆角徽章色调。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderBadgeTone {
    /// Meta / Muse 品牌蓝。
    MetaBlue,
    /// Thinking Machines 中性石墨灰。
    Slate,
    /// NVIDIA 品牌绿。
    NvidiaGreen,
    /// Mistral 品牌橙。
    MistralOrange,
    /// Amazon / AllenAI 青蓝。
    AmazonTeal,
    /// Cohere 珊瑚红。
    CohereRose,
    /// Baidu 品牌深蓝。
    BaiduBlue,
    /// 通用靛蓝兜底。
    Indigo,
}

/// 厂商徽章在当前深浅主题下的背景、边框与前景色集合。
#[derive(Debug, Clone, Copy)]
pub struct ProviderBadgePalette {
    /// 彩色/单色矢量标使用的亮面底卡背景色（在深浅主题下均保持明亮底卡）。
    pub light_card_bg: Hsla,
    /// 亮面底卡描边色。
    pub light_card_border: Hsla,
    /// 单色矢量标在亮面底卡上的深色墨迹。
    pub light_card_ink: Hsla,
    /// 纯色首字母徽章上的高对比白色文字。
    pub monogram_fg: Hsla,
}

impl ProviderBadgePalette {
    /// 从当前 [`ZhuyeTheme`] 构建厂商徽章配色集。
    pub fn from_theme(t: &ZhuyeTheme) -> Self {
        let (light_card_bg, light_card_ink, monogram_fg) = if t.is_dark {
            (t.white, t.on_white, t.white)
        } else {
            (t.surface_2, t.fg, t.on_white)
        };
        Self {
            light_card_bg,
            light_card_border: t.line_2,
            light_card_ink,
            monogram_fg,
        }
    }

    /// 解析指定色调对应的圆角首字母徽章填充色（品牌识别色不受单色状态开关降级）。
    pub fn tone_fill(&self, tone: ProviderBadgeTone) -> Hsla {
        match tone {
            ProviderBadgeTone::MetaBlue => rgb_hex(0x0064e0),
            ProviderBadgeTone::Slate => rgb_hex(0x525866),
            ProviderBadgeTone::NvidiaGreen => rgb_hex(0x4f8a10),
            ProviderBadgeTone::MistralOrange => rgb_hex(0xd96b1f),
            ProviderBadgeTone::AmazonTeal => rgb_hex(0x0f766e),
            ProviderBadgeTone::CohereRose => rgb_hex(0xc94a5a),
            ProviderBadgeTone::BaiduBlue => rgb_hex(0x2932e1),
            ProviderBadgeTone::Indigo => rgb_hex(0x4f46e5),
        }
    }
}
