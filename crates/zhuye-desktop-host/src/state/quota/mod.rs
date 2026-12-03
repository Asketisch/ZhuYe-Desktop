//! QuotaTracker 构建器 —— 把 config 中声明的 coding plan 配额接线到运行时。
//!
//! "Coding plan"(编码计划订阅,如 GLM Coding Plan / Kimi / MiniMax)在
//! config 里表现为**模型组内凭据条目**上的可选 `[quota]` 子表
//! (`[[<组id>.credentials]]` → `[quota]`)。本模块遍历所有模型组,收集
//! 所有声明了 quota 的凭据,注册到共享 `QuotaTracker`;tracker 随
//! `AgentConfig::with_quota_tracker` 进入 model_call 节点 —— 调用成功后
//! 记录用量,窗口耗尽 → `QuotaExhausted` 事件 + credential 冷却,graph
//! 层自动 failover 到池中下一个凭据。
//!
//! 逻辑与 `zhuye-agent/crates/runtime/zhuye-exec/src/runtime_config.rs`
//! 的 `build_quota_tracker` 保持一致(该文件为 headless 参考实现;桌面端
//! 不依赖 zhuye-exec,故在此平移)。submodule 不动。

pub mod smart_switch;

use tracing::info;
use zhuye_llm::SharedQuotaTracker;

use crate::state::MinimalAgent;

/// 把 `zhuye_config::QuotaSource` 映射为运行时 `QuotaProvider` 实例。
/// 返回 `None` 表示该厂商的用量 API 暂未实现(火山需 AK/SK 签名;
/// Anthropic/OpenAI usage 需 OAuth 凭据)——此时仅做本地 token 统计。
/// v1.12 智能切换:补齐上游 feat/smart-switch 的钱包余额类九家
/// (DeepSeek / Moonshot / SiliconFlow / StepFun / OpenRouter / Novita /
/// 智谱余额 / AiHubMix / new-api 中转站)。
/// `commands/config.rs` 的 `zhuye_query_plan_quota` 手动查询也复用此映射。
pub fn make_provider(
    src: &zhuye_config::QuotaSource,
) -> Option<std::sync::Arc<dyn zhuye_llm::QuotaProvider>> {
    use std::sync::Arc as StdArc;
    use zhuye_llm::{
        AihubmixQuotaProvider, DeepseekQuotaProvider, KimiQuotaProvider, MinimaxQuotaProvider,
        MoonshotQuotaProvider, NewapiQuotaProvider, NovitaQuotaProvider, OpenrouterQuotaProvider,
        SiliconflowQuotaProvider, StepfunQuotaProvider, ZenmuxQuotaProvider,
        ZhipuBalanceQuotaProvider, ZhipuQuotaProvider,
    };
    match src {
        zhuye_config::QuotaSource::Kimi => {
            Some(StdArc::new(KimiQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Zhipu => {
            Some(StdArc::new(ZhipuQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Minimax => {
            Some(StdArc::new(MinimaxQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Zenmux => {
            Some(StdArc::new(ZenmuxQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        // ── v1.12 智能切换:钱包余额类九家 ──
        zhuye_config::QuotaSource::Deepseek => {
            Some(StdArc::new(DeepseekQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Moonshot => {
            Some(StdArc::new(MoonshotQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Siliconflow => {
            Some(StdArc::new(SiliconflowQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Stepfun => {
            Some(StdArc::new(StepfunQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Openrouter => {
            Some(StdArc::new(OpenrouterQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Novita => {
            Some(StdArc::new(NovitaQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::ZhipuBalance => {
            Some(StdArc::new(ZhipuBalanceQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Aihubmix => {
            Some(StdArc::new(AihubmixQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Newapi => {
            Some(StdArc::new(NewapiQuotaProvider) as StdArc<dyn zhuye_llm::QuotaProvider>)
        }
        zhuye_config::QuotaSource::Volcengine
        | zhuye_config::QuotaSource::AnthropicUsage
        | zhuye_config::QuotaSource::OpenAIUsage => None,
    }
}

/// 遍历 config 所有模型组的 credentials,收集声明了 `quota` 的条目并
/// 注册到 `QuotaTracker`。任一模型组有 quota 声明 → `Some(tracker)`;
/// 全无 → `None`(向后兼容:不配 quota 时零开销)。
///
/// 组 id 即 registry 池名 —— 配额按「组 id → 组内凭据 → quota 配置」
/// 收集,池名与模型组一一对应。
pub fn build_quota_tracker(cfg: &zhuye_config::ZhuyeConfig) -> Option<SharedQuotaTracker> {
    let tracker = std::sync::Arc::new(zhuye_llm::QuotaTracker::new());
    let mut any = false;

    let mut register_group = |group: &str, creds: &[zhuye_config::CredentialConfig]| {
        for c in creds {
            let Some(q) = &c.quota else { continue };
            let rt_source = q.check_via.as_ref().map(|s| match s {
                zhuye_config::QuotaSource::Kimi => zhuye_llm::QuotaSource::Kimi,
                zhuye_config::QuotaSource::Zhipu => zhuye_llm::QuotaSource::Zhipu,
                zhuye_config::QuotaSource::Minimax => zhuye_llm::QuotaSource::Minimax,
                zhuye_config::QuotaSource::Zenmux => zhuye_llm::QuotaSource::Zenmux,
                zhuye_config::QuotaSource::Volcengine => zhuye_llm::QuotaSource::Volcengine,
                zhuye_config::QuotaSource::AnthropicUsage => zhuye_llm::QuotaSource::AnthropicUsage,
                zhuye_config::QuotaSource::OpenAIUsage => zhuye_llm::QuotaSource::OpenAIUsage,
                // v1.12 智能切换:钱包余额类九家(上游 feat/smart-switch)。
                zhuye_config::QuotaSource::Deepseek => zhuye_llm::QuotaSource::Deepseek,
                zhuye_config::QuotaSource::Moonshot => zhuye_llm::QuotaSource::Moonshot,
                zhuye_config::QuotaSource::Siliconflow => zhuye_llm::QuotaSource::Siliconflow,
                zhuye_config::QuotaSource::Stepfun => zhuye_llm::QuotaSource::Stepfun,
                zhuye_config::QuotaSource::Openrouter => zhuye_llm::QuotaSource::Openrouter,
                zhuye_config::QuotaSource::Novita => zhuye_llm::QuotaSource::Novita,
                zhuye_config::QuotaSource::ZhipuBalance => zhuye_llm::QuotaSource::ZhipuBalance,
                zhuye_config::QuotaSource::Aihubmix => zhuye_llm::QuotaSource::Aihubmix,
                zhuye_config::QuotaSource::Newapi => zhuye_llm::QuotaSource::Newapi,
            });
            let rt = zhuye_llm::QuotaConfig {
                window_secs: q.window_secs,
                max_tokens: q.max_tokens,
                check_via: rt_source,
            };
            tracker.register(group, &c.label, rt);
            // 注册凭据的 base_url + api_key(厂商用量 API 查询需要)。
            let base_url = c
                .base_url
                .clone()
                .unwrap_or_else(|| format!("https://{group}"));
            tracker.register_credential(group, &c.label, &base_url, &c.api_key);
            if let Some(src) = &q.check_via {
                if let Some(p) = make_provider(src) {
                    tracker.register_provider(group, &c.label, p);
                }
            }
            info!(
                group,
                label = %c.label,
                window_secs = q.window_secs,
                max_tokens = q.max_tokens,
                has_api = q.check_via.is_some(),
                "registered coding plan quota for credential"
            );
            any = true;
        }
    };

    for group in &cfg.model_group {
        let id = group.id.trim();
        if id.is_empty() {
            continue;
        }
        register_group(id, &group.credentials);
    }
    if any { Some(tracker) } else { None }
}

/// install 阶段调用:构建 tracker 并写入 inner(随 `construct_thread` 进入
/// 每个 AgentConfig)。
pub fn install_quota_tracker(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    let tracker = build_quota_tracker(cfg);
    *agent.inner.quota_tracker.lock() = tracker;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 无 quota 声明 → None(向后兼容)。
    #[test]
    fn no_quota_section_yields_none() {
        let cfg = zhuye_config::load_from_str("").expect("empty config parses");
        assert!(build_quota_tracker(&cfg).is_none());
    }

    /// 带 quota 的 credential → Some(tracker),且 (组 id,label) 可追踪;
    /// check_via 指向已实现厂商时,provider 实例也应注册。
    #[test]
    fn quota_section_registers_credential() {
        let toml = r#"
[[model_group]]
id = "anthropic"
endpoint = "anthropic"
api_key = "sk-top"

[[model_group.credentials]]
label = "glm-plan"
api_key = "sk-glm"
base_url = "https://open.bigmodel.cn/api/anthropic"

[model_group.credentials.quota]
window_secs = 3600
max_tokens = 120000
check_via = "zhipu"

[[model_group]]
id = "openai"
endpoint = "openai"

[[model_group.credentials]]
label = "no-quota"
api_key = "sk-oai"
"#;
        let cfg = zhuye_config::load_from_str(toml).expect("config parses");
        let tracker = build_quota_tracker(&cfg).expect("quota declared → tracker");
        assert!(tracker.is_tracked("anthropic", "glm-plan"));
        assert!(
            !tracker.is_tracked("openai", "no-quota"),
            "未声明 quota 的凭据不注册"
        );
    }

    /// 配额按**模型组 id** 注册(组 id 即 registry 池名)—— 同一个组里的
    /// 凭据不能串到别的组上。
    #[test]
    fn quota_is_registered_under_model_group_id() {
        let toml = r#"
[[model_group]]
id = "my-glm"
endpoint = "openai"

[[model_group.credentials]]
label = "plan-a"
api_key = "sk-a"

[model_group.credentials.quota]
window_secs = 3600
max_tokens = 1000
check_via = "zhipu"
"#;
        let cfg = zhuye_config::load_from_str(toml).expect("config parses");
        let tracker = build_quota_tracker(&cfg).expect("quota declared → tracker");
        assert!(tracker.is_tracked("my-glm", "plan-a"));
        assert!(
            !tracker.is_tracked("anthropic", "plan-a"),
            "配额只属于声明它的模型组"
        );
    }
}
