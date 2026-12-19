//! Remote mode config：重导出 `zhuye-remote-ipc::RemoteConfig` 并提供 `$ZHUYE_HOME/remote.toml` + `SecretStore` 持久化辅助。

use std::path::Path;

use serde::{Deserialize, Serialize};
pub use zhuye_remote_ipc::{DEFAULT_DAEMON_PORT, RemoteConfig, RemoteStatus, TailscaleTrustMode};
use zhuye_secrets::SecretStore;

const REMOTE_TOKEN_SECRET_KEY: &str = "remote/daemon_auth_token";

fn default_port() -> u16 {
    DEFAULT_DAEMON_PORT
}

fn default_true() -> bool {
    true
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
    #[serde(default = "default_true")]
    enable_mobile_web: bool,
    #[serde(default)]
    trust_mode: TailscaleTrustMode,
    #[serde(default = "default_true")]
    allow_remote_write: bool,
    #[serde(default = "default_true")]
    local_cli_pin_submodule: bool,
    #[serde(default)]
    manual_peers: String,
}

impl From<&RemoteConfig> for PersistedRemoteToml {
    fn from(c: &RemoteConfig) -> Self {
        Self {
            host: c.host.clone(),
            port: c.port,
            auto_connect: c.auto_connect,
            share_workspaces: c.share_workspaces,
            auto_start_daemon: c.auto_start_daemon,
            enable_mobile_web: c.enable_mobile_web,
            trust_mode: c.trust_mode,
            allow_remote_write: c.allow_remote_write,
            local_cli_pin_submodule: c.local_cli_pin_submodule,
            manual_peers: c.manual_peers.clone(),
        }
    }
}

/// 从 `$ZHUYE_HOME/remote.toml` 与加密密库加载配置；缺失时返回默认值。
pub fn load_persisted_remote_config(toml_path: Option<&Path>, load_secret: bool) -> RemoteConfig {
    let mut cfg = RemoteConfig::default();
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
        cfg.enable_mobile_web = parsed.enable_mobile_web;
        cfg.trust_mode = parsed.trust_mode;
        cfg.allow_remote_write = parsed.allow_remote_write;
        cfg.local_cli_pin_submodule = parsed.local_cli_pin_submodule;
        cfg.manual_peers = parsed.manual_peers;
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
pub fn save_persisted_remote_config(
    cfg: &RemoteConfig,
    toml_path: Option<&Path>,
    save_secret: bool,
) -> Result<(), String> {
    if let Some(path) = toml_path {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let text = toml::to_string_pretty(&PersistedRemoteToml::from(cfg))
            .map_err(|e| format!("序列化 remote.toml 失败: {e}"))?;
        crate::persistence::write_atomic(path, text.as_bytes())
            .map_err(|e| format!("写入 remote.toml 失败: {e}"))?;
    }
    if save_secret && let Ok(store) = SecretStore::open(zhuye_config::default_secrets_dir()) {
        match cfg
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

#[cfg(test)]
mod tests {
    use super::*;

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
            enable_mobile_web: false,
            trust_mode: TailscaleTrustMode::SameUserPlusToken,
            allow_remote_write: false,
            local_cli_pin_submodule: false,
            manual_peers: "100.107.6.115:4732".into(),
        };
        save_persisted_remote_config(&cfg, Some(&file), false).unwrap();
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(!raw.contains("super-secret-token"));
        let loaded = load_persisted_remote_config(Some(&file), false);
        assert_eq!(loaded.host, "mac.tail.ts.net");
        assert_eq!(loaded.port, 4799);
        assert!(loaded.auto_connect);
        assert!(!loaded.share_workspaces);
        assert!(!loaded.enable_mobile_web);
        assert_eq!(loaded.trust_mode, TailscaleTrustMode::SameUserPlusToken);
        assert!(!loaded.allow_remote_write);
        assert!(!loaded.local_cli_pin_submodule);
        assert_eq!(loaded.manual_peers, "100.107.6.115:4732");
    }
}
