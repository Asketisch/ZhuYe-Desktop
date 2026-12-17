//! Remote mode config：Tailscale P2P 共享、远端 daemon 目标与持久化的运行时配置。
//!
//! 非敏感字段原子落盘至 `$ZHUYE_HOME/remote.toml`（测试隔离实例落独立 `TempDir`），
//! 可选共享 Bearer Token 经 `zhuye-secrets` 加密保存（`remote/daemon_auth_token`），
//! 绝不在明文配置文件落盘。

use std::path::Path;

use serde::{Deserialize, Serialize};
use zhuye_secrets::SecretStore;

const REMOTE_TOKEN_SECRET_KEY: &str = "remote/daemon_auth_token";

fn default_port() -> u16 {
    crate::domain::tailscale::DEFAULT_DAEMON_PORT
}

fn default_true() -> bool {
    true
}

/// Tailscale 跨设备来访鉴权策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TailscaleTrustMode {
    /// 默认：仅绑定 Tailscale 网卡与本机回环，通过 `tailscale whois` 校验同一 UserID 自动免密互通。
    #[default]
    SameUserAuto,
    /// 同 Tailscale UserID 校验之外，同时要求匹配 Bearer Token。
    SameUserPlusToken,
    /// 兼容传统局域网/移动端模式（绑定 `0.0.0.0`，强制校验 Bearer Token）。
    TokenOnly,
}

/// 用户可编辑的远端与 Tailscale P2P 共享配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RemoteConfig {
    /// 远端 daemon 的 `host:port`（iOS 或其他机器）。
    #[serde(default)]
    pub host: String,
    /// 监听或连接端口；默认 4732（`DEFAULT_DAEMON_PORT`）。
    #[serde(default = "default_port")]
    pub port: u16,
    /// 可选共享 Bearer Token（落盘走 `zhuye-secrets`，不在 `remote.toml` 明文存储）。
    #[serde(default)]
    pub auth_token: Option<String>,
    /// 是否在启动时自动连接手动指定的远端目标。
    #[serde(default)]
    pub auto_connect: bool,
    /// 是否向同一 Tailscale 用户下的其他 ZhuYe 桌面端共享本机工作区目录。
    #[serde(default = "default_true")]
    pub share_workspaces: bool,
    /// 启动时（且 Tailscale 处于 Running）是否自动拉起本机 P2P 共享服务。
    #[serde(default = "default_true")]
    pub auto_start_daemon: bool,
    /// Tailscale 跨设备访问信任模式。
    #[serde(default)]
    pub trust_mode: TailscaleTrustMode,
    /// 是否允许同一 Tailscale 用户的其他设备读写/发起对话（关闭则为只读目录与状态巡检）。
    #[serde(default = "default_true")]
    pub allow_remote_write: bool,
    /// 本机 CLI 下载安装是否优先锁定 `zhuye-agent` submodule 版本。
    #[serde(default = "default_true")]
    pub local_cli_pin_submodule: bool,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: default_port(),
            auth_token: None,
            auto_connect: false,
            share_workspaces: true,
            auto_start_daemon: true,
            trust_mode: TailscaleTrustMode::SameUserAuto,
            allow_remote_write: true,
            local_cli_pin_submodule: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
struct PersistedRemoteToml {
    #[serde(default)]
    host: String,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default)]
    auto_connect: bool,
    #[serde(default = "default_true")]
    share_workspaces: bool,
    #[serde(default = "default_true")]
    auto_start_daemon: bool,
    #[serde(default)]
    trust_mode: TailscaleTrustMode,
    #[serde(default = "default_true")]
    allow_remote_write: bool,
    #[serde(default = "default_true")]
    local_cli_pin_submodule: bool,
}

impl From<&RemoteConfig> for PersistedRemoteToml {
    fn from(c: &RemoteConfig) -> Self {
        Self {
            host: c.host.clone(),
            port: c.port,
            auto_connect: c.auto_connect,
            share_workspaces: c.share_workspaces,
            auto_start_daemon: c.auto_start_daemon,
            trust_mode: c.trust_mode,
            allow_remote_write: c.allow_remote_write,
            local_cli_pin_submodule: c.local_cli_pin_submodule,
        }
    }
}

impl RemoteConfig {
    /// 渲染为 `host:port` 字符串。
    pub fn endpoint(&self) -> String {
        if self.host.contains(':') {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// 当 host 和 auth_token 都已设置时返回 true（手工远端目标就绪条件）。
    pub fn is_ready(&self) -> bool {
        !self.host.is_empty() && self.auth_token.as_deref().is_some_and(|t| !t.is_empty())
    }

    /// 从 `$ZHUYE_HOME/remote.toml` 与加密密库加载配置；缺失时返回默认值。
    pub fn load_persisted(toml_path: Option<&Path>, load_secret: bool) -> Self {
        let mut cfg = Self::default();
        if let Some(path) = toml_path
            && let Ok(raw) = std::fs::read_to_string(path)
            && let Ok(parsed) = toml::from_str::<PersistedRemoteToml>(&raw)
        {
            cfg.host = parsed.host;
            cfg.port = if parsed.port == 0 {
                default_port()
            } else {
                parsed.port
            };
            cfg.auto_connect = parsed.auto_connect;
            cfg.share_workspaces = parsed.share_workspaces;
            cfg.auto_start_daemon = parsed.auto_start_daemon;
            cfg.trust_mode = parsed.trust_mode;
            cfg.allow_remote_write = parsed.allow_remote_write;
            cfg.local_cli_pin_submodule = parsed.local_cli_pin_submodule;
        }
        if load_secret
            && let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir())
            && let Ok(Some(tok)) = store.get(REMOTE_TOKEN_SECRET_KEY)
        {
            let clean = tok.trim().to_string();
            if !clean.is_empty() {
                cfg.auth_token = Some(clean);
            }
        }
        cfg
    }

    /// 将非敏感配置原子写入 `remote.toml`，并将可选 `auth_token` 存入加密密库。
    pub fn save_persisted(
        &self,
        toml_path: Option<&Path>,
        save_secret: bool,
    ) -> Result<(), String> {
        if let Some(path) = toml_path {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败: {e}"))?;
            }
            let text = toml::to_string_pretty(&PersistedRemoteToml::from(self))
                .map_err(|e| format!("序列化 remote.toml 失败: {e}"))?;
            crate::persistence::write_atomic(path, text.as_bytes())
                .map_err(|e| format!("写入 remote.toml 失败: {e}"))?;
        }
        if save_secret && let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir()) {
            match self
                .auth_token
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                Some(tok) => {
                    let _ = store.set(REMOTE_TOKEN_SECRET_KEY, tok);
                }
                None => {
                    let _ = store.delete(REMOTE_TOKEN_SECRET_KEY);
                }
            }
        }
        Ok(())
    }
}

/// desktop 侧的运行时状态（传输 up/down、最近一次错误等）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    /// `connected` | `disconnected` | `error`。
    pub state: String,
    /// 自由格式的诊断信息（最近一次错误 / 连接提示）。
    pub message: Option<String>,
    /// 当 `state == connected` 时，表示当前连接到的 host。
    pub endpoint: Option<String>,
    /// 进入当前状态的 Unix 毫秒时间戳。
    pub since_ms: Option<i64>,
}

impl RemoteStatus {
    pub fn disconnected(message: impl Into<String>) -> Self {
        Self {
            state: "disconnected".into(),
            message: Some(message.into()),
            endpoint: None,
            since_ms: Some(now_epoch_ms()),
        }
    }
}

fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_endpoint_uses_default_port() {
        let cfg = RemoteConfig {
            host: "node.tail.net".into(),
            ..Default::default()
        };
        assert_eq!(cfg.endpoint(), "node.tail.net:4732");
    }

    #[test]
    fn endpoint_preserves_explicit_port() {
        let cfg = RemoteConfig {
            host: "node.tail.net:5555".into(),
            ..Default::default()
        };
        assert_eq!(cfg.endpoint(), "node.tail.net:5555");
    }

    #[test]
    fn is_ready_requires_both_host_and_token() {
        let mut cfg = RemoteConfig::default();
        assert!(!cfg.is_ready(), "empty config not ready");
        cfg.host = "host".into();
        assert!(!cfg.is_ready(), "missing token");
        cfg.auth_token = Some("t".into());
        assert!(cfg.is_ready(), "both host + token ready");
    }

    #[test]
    fn persisted_toml_excludes_plaintext_token_and_roundtrips_fields() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote.toml");
        let cfg = RemoteConfig {
            host: "mac.tail.ts.net".into(),
            port: 4799,
            auth_token: Some("super-secret-token".into()),
            auto_connect: true,
            share_workspaces: false,
            auto_start_daemon: true,
            trust_mode: TailscaleTrustMode::SameUserPlusToken,
            allow_remote_write: false,
            local_cli_pin_submodule: false,
        };
        cfg.save_persisted(Some(&file), false).unwrap();
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(!raw.contains("super-secret-token"));
        let loaded = RemoteConfig::load_persisted(Some(&file), false);
        assert_eq!(loaded.host, "mac.tail.ts.net");
        assert_eq!(loaded.port, 4799);
        assert!(loaded.auto_connect);
        assert!(!loaded.share_workspaces);
        assert_eq!(loaded.trust_mode, TailscaleTrustMode::SameUserPlusToken);
        assert!(!loaded.allow_remote_write);
        assert!(!loaded.local_cli_pin_submodule);
    }

    #[test]
    fn disconnected_status_carries_since_ms() {
        let s = RemoteStatus::disconnected("no peer");
        assert_eq!(s.state, "disconnected");
        assert_eq!(s.message.as_deref(), Some("no peer"));
        assert!(s.since_ms.is_some());
    }
}
