//! coding plan 配额接线 —— 把 config 中声明的配额接到运行时 `QuotaTracker`。
//!
//! "Coding plan"(编码计划订阅,如 GLM Coding Plan / Kimi / MiniMax)在
//! config 里表现为**模型组内凭据条目**上的可选 `[quota]` 子表
//! (`[[<组id>.credentials]]` → `[quota]`)。tracker 随
//! `AgentConfig::with_quota_tracker` 进入 model_call 节点 —— 调用成功后
//! 记录用量,窗口耗尽 → `QuotaExhausted` 事件 + credential 冷却,graph
//! 层自动 failover 到池中下一个凭据。
//!
//! tracker 的构建与厂商 provider 映射**单源在上游**:
//! `ZhuyeConfig::build_quota_tracker`(`zhuye-config`)与
//! `QuotaSource::build_provider`(`zhuye-llm`)。headless 与库门面两条入口
//! 消费的就是它们,桌面同源 —— 新增配额厂商时上游落位一次即三个前端同步
//! 生效,桌面不再平移一份镜像实现(新增 `QuotaSource` 变体时上游编译期
//! 穷尽匹配会强制落位,桌面零适配)。
//!
//! 桌面只负责宿主侧的两件事:tracker 的安装(`inner.quota_tracker`,随
//! `construct_thread` 进入每个 `AgentConfig`)与持久化窗口的恢复(见
//! [`install_quota_tracker`])。

pub mod smart_switch;

use std::sync::Arc;

use crate::state::MinimalAgent;

/// 把配额来源映射为在线查询 `QuotaProvider`(上游单源的桌面入口)。
///
/// `None` 表示该厂商的用量 API 暂未实现(火山需 AK/SK 签名;Anthropic /
/// OpenAI usage 需 OAuth 凭据)—— 此时仅做本地 token 统计。
/// `services::config` 的手动查余额复用此映射。
pub fn make_provider(src: &zhuye_config::QuotaSource) -> Option<Arc<dyn zhuye_llm::QuotaProvider>> {
    src.build_provider()
}

/// install / 热重载阶段调用:构建 tracker、恢复持久化窗口并写入 `inner`。
///
/// **必须 `load_state`**:引擎每次 `record_usage` 后把窗口状态 best-effort
/// 写到 `~/.zhuye/quota-state.json`,但恢复只发生在显式调用处 —— headless
/// 与库门面在建好 tracker 后都会调。漏掉这一步,重启或任何触发 tracker
/// 重建的配置保存都会把已用额度清零,已耗尽的 coding plan 立刻"复活"。
/// `load_state` 只恢复已注册且未过期的窗口,文件缺失或损坏为 no-op。
pub fn install_quota_tracker(agent: &MinimalAgent, cfg: &zhuye_config::ZhuyeConfig) {
    let tracker = cfg.build_quota_tracker();
    if let Some(tracker) = &tracker {
        tracker.load_state();
    }
    *agent.inner.quota_tracker.lock() = tracker;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 无 quota 声明 → `None`(向后兼容:不配 quota 时零开销)。
    #[test]
    fn install_without_quota_declarations_clears_slot() {
        let agent = MinimalAgent::new_empty_isolated();
        *agent.inner.quota_tracker.lock() = Some(zhuye_llm::QuotaTracker::new().into());
        let cfg = zhuye_config::load_from_str("").expect("empty config parses");
        install_quota_tracker(&agent, &cfg);
        assert!(agent.inner.quota_tracker.lock().is_none());
    }

    /// 持久化窗口必须随 tracker 安装一起恢复。
    ///
    /// 引擎把窗口状态写到 `quota-state.json` 后只在 `load_state` 处读回;
    /// 漏掉即「重启后配额清零」。状态文件写进隔离测试 home,组 id 全进程
    /// 唯一 —— 同进程其他用例即使改写同一文件也不会命中本用例的键。
    #[test]
    fn install_quota_tracker_restores_persisted_windows() {
        let agent = MinimalAgent::new_empty_isolated();
        let home = crate::state::agent::ensure_isolated_zhuye_home().expect("隔离测试 home");
        let state_path = home.join("quota-state.json");
        let cfg = zhuye_config::load_from_str(
            "[[model_group]]\nid = \"zy-quota-restore\"\nendpoint = \"openai\"\n\n\
             [[model_group.credentials]]\nlabel = \"plan-a\"\napi_key = \"sk-a\"\n\n\
             [model_group.credentials.quota]\nwindow_secs = 3600\nmax_tokens = 100000\n",
        )
        .expect("config parses");
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        // 原始字符串不处理行续接,JSON 记录保持单行。
        let record = format!(
            r#"{{"provider":"zy-quota-restore","label":"plan-a","window_start_ms":{},"used_tokens":1234}}"#,
            now_ms - 60_000,
        );
        std::fs::write(&state_path, format!("[{record}]")).unwrap();

        install_quota_tracker(&agent, &cfg);

        let restored = agent
            .inner
            .quota_tracker
            .lock()
            .clone()
            .and_then(|tracker| tracker.used_tokens("zy-quota-restore", "plan-a"));
        let _ = std::fs::remove_file(&state_path);
        assert_eq!(
            restored,
            Some(1234),
            "未过期窗口的已用额度必须从 quota-state.json 恢复"
        );
    }
}
