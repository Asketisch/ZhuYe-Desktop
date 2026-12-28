//! `[plugins.wasm]` —— WASM `@0.3.0` 签名信任、出站 HTTP 白名单与 KV 持久化策略服务。

use serde::{Deserialize, Serialize};
use zhuye_config::{PluginWasmConfig, WasmTrustMode};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

const MIN_HTTP_TIMEOUT_SECS: u64 = 1;
const MAX_HTTP_TIMEOUT_SECS: u64 = 300;
const MIN_BYTES_LIMIT: usize = 1024;
const MAX_BYTES_LIMIT: usize = 16 * 1024 * 1024;
const MIN_KV_KEYS: usize = 1;
const MAX_KV_KEYS: usize = 4096;

/// 暴露给桌面 UI 的 `[plugins.wasm]` 策略快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginWasmPolicySnapshot {
    /// `"off"` | `"optional_verified"` | `"require_signature"`。
    pub trust_mode: String,
    pub trusted_public_keys: Vec<String>,
    pub http_allowlist: Vec<String>,
    pub http_timeout_secs: u64,
    pub http_max_response_bytes: usize,
    pub persist_kv: bool,
    pub max_kv_keys: usize,
    pub max_kv_total_bytes: usize,
}

impl Default for PluginWasmPolicySnapshot {
    fn default() -> Self {
        Self::from_config(&PluginWasmConfig::default())
    }
}

impl PluginWasmPolicySnapshot {
    /// 从上游 `zhuye_config::PluginWasmConfig` 投影。
    pub fn from_config(cfg: &PluginWasmConfig) -> Self {
        let trust_mode = match cfg.trust_mode {
            WasmTrustMode::Off => "off",
            WasmTrustMode::OptionalVerified => "optional_verified",
            WasmTrustMode::RequireSignature => "require_signature",
        }
        .to_string();
        Self {
            trust_mode,
            trusted_public_keys: cfg.trusted_public_keys.clone(),
            http_allowlist: cfg.http_allowlist.clone(),
            http_timeout_secs: cfg.http_timeout_secs,
            http_max_response_bytes: cfg.http_max_response_bytes,
            persist_kv: cfg.persist_kv,
            max_kv_keys: cfg.max_kv_keys,
            max_kv_total_bytes: cfg.max_kv_total_bytes,
        }
    }
}

/// 校验并归一化 `[plugins.wasm]` 策略（严格拦截非法公钥、含协议头域名与越界配额）。
pub fn validate_and_normalize_wasm_policy(
    snapshot: &PluginWasmPolicySnapshot,
) -> HostResult<PluginWasmConfig> {
    let trust_mode = match snapshot.trust_mode.trim().to_ascii_lowercase().as_str() {
        "off" => WasmTrustMode::Off,
        "optional_verified" => WasmTrustMode::OptionalVerified,
        "require_signature" => WasmTrustMode::RequireSignature,
        other => {
            return Err(HostError {
                msg: format!("无效的 WASM 签名模式: {other}"),
            });
        }
    };

    let mut trusted_public_keys = Vec::new();
    for raw in &snapshot.trusted_public_keys {
        let pk = raw.trim().to_ascii_lowercase();
        if pk.is_empty() {
            continue;
        }
        if pk.len() != 64 || !pk.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HostError {
                msg: format!("可信 Ed25519 公钥必须是 64 位十六进制字符串: {pk}"),
            });
        }
        if !trusted_public_keys.contains(&pk) {
            trusted_public_keys.push(pk);
        }
    }
    if trust_mode == WasmTrustMode::RequireSignature && trusted_public_keys.is_empty() {
        return Err(HostError {
            msg: "强制验签模式至少需要配置一把可信 Ed25519 公钥".into(),
        });
    }

    let mut http_allowlist = Vec::new();
    for raw in &snapshot.http_allowlist {
        let dom = raw.trim().to_ascii_lowercase();
        if dom.is_empty() {
            continue;
        }
        if dom.contains("://")
            || dom.contains('/')
            || dom.chars().any(char::is_whitespace)
            || dom == "*"
            || dom == "*."
        {
            return Err(HostError {
                msg: format!("HTTP 白名单仅接受域名或 *.domain 通配符: {dom}"),
            });
        }
        if !http_allowlist.contains(&dom) {
            http_allowlist.push(dom);
        }
    }

    if !(MIN_HTTP_TIMEOUT_SECS..=MAX_HTTP_TIMEOUT_SECS).contains(&snapshot.http_timeout_secs) {
        return Err(HostError {
            msg: format!(
                "HTTP 超时必须在 {MIN_HTTP_TIMEOUT_SECS}..={MAX_HTTP_TIMEOUT_SECS} 秒范围内"
            ),
        });
    }
    if !(MIN_BYTES_LIMIT..=MAX_BYTES_LIMIT).contains(&snapshot.http_max_response_bytes) {
        return Err(HostError {
            msg: "HTTP 响应体上限必须在 1 KiB..=16 MiB 范围内".into(),
        });
    }
    if !(MIN_KV_KEYS..=MAX_KV_KEYS).contains(&snapshot.max_kv_keys) {
        return Err(HostError {
            msg: format!("KV 最大键数必须在 {MIN_KV_KEYS}..={MAX_KV_KEYS} 范围内"),
        });
    }
    if !(MIN_BYTES_LIMIT..=MAX_BYTES_LIMIT).contains(&snapshot.max_kv_total_bytes) {
        return Err(HostError {
            msg: "KV 总容量上限必须在 1 KiB..=16 MiB 范围内".into(),
        });
    }

    Ok(PluginWasmConfig {
        trust_mode,
        trusted_public_keys,
        http_allowlist,
        http_timeout_secs: snapshot.http_timeout_secs,
        http_max_response_bytes: snapshot.http_max_response_bytes,
        persist_kv: snapshot.persist_kv,
        max_kv_keys: snapshot.max_kv_keys,
        max_kv_total_bytes: snapshot.max_kv_total_bytes,
    })
}

/// 读取当前配置生效的 `[plugins.wasm]` 策略快照。
pub fn get_plugin_wasm_policy(agent: &MinimalAgent) -> PluginWasmPolicySnapshot {
    agent.read_cfg(|cfg| PluginWasmPolicySnapshot::from_config(&cfg.plugins.wasm))
}

/// 校验、写盘并热重载 `[plugins.wasm]` 安全策略。
pub async fn save_plugin_wasm_policy(
    agent: &MinimalAgent,
    policy: PluginWasmPolicySnapshot,
) -> HostResult<PluginWasmPolicySnapshot> {
    let validated = validate_and_normalize_wasm_policy(&policy)?;
    let out = PluginWasmPolicySnapshot::from_config(&validated);
    crate::state::config_tx::mutate_config_checked(
        agent,
        crate::state::config_tx::ReloadMode::Strict,
        crate::state::config_tx::CatalogSync::ReconcileFromConfig,
        |cfg| {
            if cfg.plugins.wasm == validated {
                return Ok(crate::state::config_tx::TxStep::Unchanged(()));
            }
            cfg.plugins.wasm = validated.clone();
            Ok(crate::state::config_tx::TxStep::Commit(()))
        },
    )
    .await?;
    let _ = crate::services::desktop_plugins::refresh_desktop_plugins(agent);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_wasm_policy_boundaries_strictly() {
        let def = PluginWasmPolicySnapshot::default();
        assert_eq!(def.trust_mode, "off");
        assert!(validate_and_normalize_wasm_policy(&def).is_ok());

        let mut bad_mode = def.clone();
        bad_mode.trust_mode = "yolo".into();
        assert!(validate_and_normalize_wasm_policy(&bad_mode).is_err());

        let mut req_no_key = def.clone();
        req_no_key.trust_mode = "require_signature".into();
        assert!(validate_and_normalize_wasm_policy(&req_no_key).is_err());

        let mut bad_key = def.clone();
        bad_key.trusted_public_keys = vec!["abcd".into()];
        assert!(validate_and_normalize_wasm_policy(&bad_key).is_err());

        let mut bad_host = def.clone();
        bad_host.http_allowlist = vec!["https://api.example.com".into()];
        assert!(validate_and_normalize_wasm_policy(&bad_host).is_err());

        let mut wild_star = def.clone();
        wild_star.http_allowlist = vec!["*".into()];
        assert!(validate_and_normalize_wasm_policy(&wild_star).is_err());

        let valid_pk = "a1".repeat(32);
        let ok = PluginWasmPolicySnapshot {
            trust_mode: "require_signature".into(),
            trusted_public_keys: vec![valid_pk.to_uppercase(), valid_pk.clone()],
            http_allowlist: vec!["API.Example.Com".into(), "api.example.com".into()],
            http_timeout_secs: 15,
            http_max_response_bytes: 256 * 1024,
            persist_kv: true,
            max_kv_keys: 128,
            max_kv_total_bytes: 128 * 1024,
        };
        let norm = validate_and_normalize_wasm_policy(&ok).expect("valid policy");
        assert_eq!(norm.trusted_public_keys, vec![valid_pk]);
        assert_eq!(norm.http_allowlist, vec!["api.example.com"]);
    }

    #[tokio::test]
    async fn saves_and_reloads_wasm_policy_in_isolated_agent() {
        let agent = MinimalAgent::new_empty_isolated();
        let pk = "0f".repeat(32);
        let next = PluginWasmPolicySnapshot {
            trust_mode: "optional_verified".into(),
            trusted_public_keys: vec![pk.clone()],
            http_allowlist: vec!["*.github.com".into()],
            http_timeout_secs: 20,
            http_max_response_bytes: 1024 * 1024,
            persist_kv: true,
            max_kv_keys: 96,
            max_kv_total_bytes: 256 * 1024,
        };
        let saved = save_plugin_wasm_policy(&agent, next).await.expect("save");
        assert_eq!(saved.trust_mode, "optional_verified");
        let loaded = get_plugin_wasm_policy(&agent);
        assert_eq!(loaded, saved);
        assert_eq!(loaded.trusted_public_keys, vec![pk]);
    }
}
