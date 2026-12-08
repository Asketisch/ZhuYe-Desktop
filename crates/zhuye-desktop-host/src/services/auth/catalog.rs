//! 提供商与网页授权方式能力目录。

use serde::{Deserialize, Serialize};
use zhuye_config::ModelGroupSection;

use crate::services::models::{PresetRegion, is_zhipu_group, resolve_preset_context};

/// 智谱站区。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZhipuSite {
    BigModel,
    Zai,
}

impl ZhipuSite {
    pub fn api_provider_name(self) -> &'static str {
        match self {
            Self::BigModel => "bigmodel",
            Self::Zai => "zai",
        }
    }
}

/// 阶跃星辰（StepFun）站区。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepFunSite {
    Cn,
    Global,
}

/// MiniMax Code 站区。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MiniMaxSite {
    Cn,
    Global,
}

/// 桌面端支持的浏览器登录授权协议种类。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AuthMethodKind {
    ZhipuBrowser { site: ZhipuSite },
    StepFunBrowser { site: StepFunSite },
    MiniMaxDevice { site: MiniMaxSite },
    XiaomiMimoBrowser,
    CursorBrowser,
    OpenAIChatGptOAuth,
    GitHubCopilotDevice,
    OpenRouterPkce,
}

/// 面向 UI 展示的可用授权选项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthMethodOption {
    pub id: String,
    pub method: AuthMethodKind,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub supports_custom_host: bool,
}

/// 计算指定模型组（或正在编辑的预设/区域上下文）可用的网页授权入口。
pub fn auth_methods_for_group(
    group: &ModelGroupSection,
    preset_id: Option<&str>,
    active_region: Option<PresetRegion>,
) -> Vec<AuthMethodOption> {
    let ctx = resolve_preset_context(group, preset_id);
    let family_id = ctx.as_ref().map(|c| c.family.id).unwrap_or("");
    let gid = group.id.trim().to_ascii_lowercase();
    let url = group
        .base_url
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();

    if family_id == "zhipu" || is_zhipu_group(group, preset_id) {
        let bm = AuthMethodOption {
            id: "zhipu-bigmodel".into(),
            method: AuthMethodKind::ZhipuBrowser {
                site: ZhipuSite::BigModel,
            },
            title_zh: "智谱 BigModel 网页授权（国内）",
            title_en: "Sign in with BigModel (China)",
            supports_custom_host: false,
        };
        let zai = AuthMethodOption {
            id: "zhipu-zai".into(),
            method: AuthMethodKind::ZhipuBrowser {
                site: ZhipuSite::Zai,
            },
            title_zh: "Z.ai 网页授权（海外）",
            title_en: "Sign in with Z.ai (Global)",
            supports_custom_host: false,
        };
        let prefer_zai = active_region == Some(PresetRegion::Overseas)
            || url.contains("z.ai")
            || preset_id.is_some_and(|p| p.starts_with("zai"));
        return if prefer_zai {
            vec![zai, bm]
        } else {
            vec![bm, zai]
        };
    }

    if family_id == "stepfun" || gid.contains("stepfun") || url.contains("stepfun") {
        let cn = AuthMethodOption {
            id: "stepfun-cn".into(),
            method: AuthMethodKind::StepFunBrowser {
                site: StepFunSite::Cn,
            },
            title_zh: "阶跃星辰网页授权（国内站）",
            title_en: "Sign in with StepFun (China)",
            supports_custom_host: false,
        };
        let global = AuthMethodOption {
            id: "stepfun-global".into(),
            method: AuthMethodKind::StepFunBrowser {
                site: StepFunSite::Global,
            },
            title_zh: "StepFun 网页授权（国际站）",
            title_en: "Sign in with StepFun (Global)",
            supports_custom_host: false,
        };
        let prefer_global = active_region == Some(PresetRegion::Overseas)
            || url.contains("stepfun.ai")
            || preset_id.is_some_and(|p| p.contains("global"));
        return if prefer_global {
            vec![global, cn]
        } else {
            vec![cn, global]
        };
    }

    if family_id == "minimax" || gid.contains("minimax") || url.contains("minimax") {
        let cn = AuthMethodOption {
            id: "minimax-cn".into(),
            method: AuthMethodKind::MiniMaxDevice {
                site: MiniMaxSite::Cn,
            },
            title_zh: "MiniMax Code 网页授权（国内）",
            title_en: "Sign in with MiniMax Code (China)",
            supports_custom_host: false,
        };
        let global = AuthMethodOption {
            id: "minimax-global".into(),
            method: AuthMethodKind::MiniMaxDevice {
                site: MiniMaxSite::Global,
            },
            title_zh: "MiniMax Code 网页授权（海外）",
            title_en: "Sign in with MiniMax Code (Global)",
            supports_custom_host: false,
        };
        let prefer_global = active_region == Some(PresetRegion::Overseas)
            || url.contains("minimax.io")
            || preset_id == Some("minimax");
        return if prefer_global {
            vec![global, cn]
        } else {
            vec![cn, global]
        };
    }

    if family_id == "xiaomi-mimo" || gid.contains("mimo") || url.contains("xiaomimimo") {
        return vec![AuthMethodOption {
            id: "xiaomi-mimo".into(),
            method: AuthMethodKind::XiaomiMimoBrowser,
            title_zh: "小米账号扫码 / 网页登录 MiMo",
            title_en: "Sign in with Xiaomi Account",
            supports_custom_host: false,
        }];
    }

    if family_id == "cursor" || gid.contains("cursor") || url.contains("cursor.sh") {
        return vec![AuthMethodOption {
            id: "cursor-browser".into(),
            method: AuthMethodKind::CursorBrowser,
            title_zh: "Cursor 网页授权登录",
            title_en: "Sign in with Cursor",
            supports_custom_host: false,
        }];
    }

    if family_id == "openai" || gid == "openai" || url.contains("api.openai.com") {
        return vec![AuthMethodOption {
            id: "openai-oauth".into(),
            method: AuthMethodKind::OpenAIChatGptOAuth,
            title_zh: "ChatGPT 账号登录授权",
            title_en: "Sign in with ChatGPT",
            supports_custom_host: false,
        }];
    }

    if family_id == "github-copilot" || gid.contains("copilot") || url.contains("githubcopilot.com")
    {
        return vec![AuthMethodOption {
            id: "github-copilot".into(),
            method: AuthMethodKind::GitHubCopilotDevice,
            title_zh: "GitHub Copilot 登录授权",
            title_en: "Sign in with GitHub Copilot",
            supports_custom_host: true,
        }];
    }

    if family_id == "openrouter" || gid == "openrouter" || url.contains("openrouter.ai") {
        return vec![AuthMethodOption {
            id: "openrouter-pkce".into(),
            method: AuthMethodKind::OpenRouterPkce,
            title_zh: "OpenRouter 网页授权获取 Key",
            title_en: "Authorize with OpenRouter",
            supports_custom_host: false,
        }];
    }

    Vec::new()
}
