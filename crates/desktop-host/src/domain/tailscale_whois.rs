//! Tailscale 对端网段校验与 `tailscale whois --json` 同用户鉴权实现。

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use super::tailscale::resolve_tailscale_bin;

const WHOIS_TIMEOUT: Duration = Duration::from_millis(1500);
const WHOIS_CACHE_TTL: Duration = Duration::from_secs(30);

/// `tailscale whois --json` 解析后的来访节点与用户身份。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleWhoisInfo {
    /// 来访者所属 Tailscale 用户 ID。
    pub user_id: i64,
    /// 来访者登录名。
    pub login_name: String,
    /// 来访者显示名。
    pub display_name: String,
    /// 来访节点 ID。
    pub node_id: String,
    /// 来访节点名。
    pub node_name: String,
}

type WhoisCache = HashMap<(PathBuf, IpAddr), (Instant, TailscaleWhoisInfo)>;

static WHOIS_CACHE: LazyLock<Mutex<WhoisCache>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// 判断 IP 是否属于本机回环或 Tailscale 虚拟网段（`100.64.0.0/10` / `fd7a:115c:a1e0::/48`）。
pub fn is_tailscale_or_loopback_ip(ip: IpAddr) -> bool {
    if ip.is_loopback() {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            let bits = u32::from(v4);
            (bits & 0xffc0_0000) == 0x6440_0000
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_tailscale_or_loopback_ip(IpAddr::V4(mapped));
            }
            let seg = v6.segments();
            seg[0] == 0xfd7a && seg[1] == 0x115c && seg[2] == 0xa1e0
        }
    }
}

/// 解析 `tailscale whois --json` 原始响应字节。
pub fn parse_whois_json(bytes: &[u8]) -> Result<TailscaleWhoisInfo, String> {
    let val: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("解析 tailscale whois JSON 失败: {e}"))?;
    let user_prof = val
        .get("UserProfile")
        .ok_or_else(|| "tailscale whois 响应缺少 UserProfile".to_string())?;
    let user_id = user_prof
        .get("ID")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "tailscale whois 响应缺少 UserProfile.ID".to_string())?;
    let login_name = user_prof
        .get("LoginName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let display_name = user_prof
        .get("DisplayName")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&login_name)
        .to_string();
    let node = val.get("Node");
    let node_id = node
        .and_then(|n| {
            n.get("StableID").or_else(|| n.get("ID")).and_then(|v| {
                v.as_str()
                    .map(ToOwned::to_owned)
                    .or_else(|| v.as_i64().map(|x| x.to_string()))
            })
        })
        .unwrap_or_default();
    let node_name = node
        .and_then(|n| n.get("ComputedName").or_else(|| n.get("Name")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim_end_matches('.')
        .to_string();
    Ok(TailscaleWhoisInfo {
        user_id,
        login_name,
        display_name,
        node_id,
        node_name,
    })
}

/// 查询指定对端 IP 的 Tailscale 身份信息（带 30s 短时缓存）。
pub async fn whois_peer_ip(ip: IpAddr) -> Result<TailscaleWhoisInfo, String> {
    let bin = resolve_tailscale_bin();
    let cache_key = (bin.clone(), ip);
    {
        let mut cache = WHOIS_CACHE.lock();
        if let Some((ts, info)) = cache.get(&cache_key) {
            if ts.elapsed() < WHOIS_CACHE_TTL {
                return Ok(info.clone());
            }
            cache.remove(&cache_key);
        }
    }

    let mut cmd = Command::new(&bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.args(["whois", "--json", &ip.to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = tokio::time::timeout(WHOIS_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "tailscale whois 超时".to_string())?
        .map_err(|e| format!("执行 tailscale whois 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "tailscale whois 拒绝未知节点({ip}): {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let info = parse_whois_json(&out.stdout)?;
    WHOIS_CACHE
        .lock()
        .insert(cache_key, (Instant::now(), info.clone()));
    Ok(info)
}

/// 校验来访连接 IP 属于 Tailscale（或回环）且对应的 Tailscale UserID 与本机一致。
pub async fn verify_same_user_peer(
    peer_ip: IpAddr,
    expected_user_id: i64,
) -> Result<TailscaleWhoisInfo, String> {
    if !is_tailscale_or_loopback_ip(peer_ip) {
        return Err(format!("拒绝非 Tailscale 网段来源 IP: {peer_ip}"));
    }
    let info = whois_peer_ip(peer_ip).await?;
    if info.user_id != expected_user_id {
        return Err(format!(
            "来访 Tailscale 用户 ({}) 与本机登录用户 ({expected_user_id}) 不一致",
            info.user_id
        ));
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn recognizes_tailscale_cgnat_ula_and_loopback_only() {
        assert!(is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::new(
            100, 64, 0, 1
        ))));
        assert!(is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::new(
            100, 127, 255, 254
        ))));
        assert!(!is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::new(
            192, 168, 1, 10
        ))));
        assert!(!is_tailscale_or_loopback_ip(IpAddr::V4(Ipv4Addr::new(
            10, 0, 0, 5
        ))));
        assert!(is_tailscale_or_loopback_ip(IpAddr::V6(Ipv6Addr::new(
            0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1
        ))));
        assert!(!is_tailscale_or_loopback_ip(IpAddr::V6(Ipv6Addr::new(
            0x2001, 0xdb8, 0, 0, 0, 0, 0, 1
        ))));
    }

    #[test]
    fn parses_tailscale_whois_payload() {
        let raw = serde_json::json!({
            "Node": {
                "StableID": "node-abc",
                "ComputedName": "studio-mac.tail.ts.net."
            },
            "UserProfile": {
                "ID": 1001,
                "LoginName": "alice@example.com",
                "DisplayName": "Alice"
            }
        });
        let parsed = parse_whois_json(&serde_json::to_vec(&raw).unwrap()).unwrap();
        assert_eq!(parsed.user_id, 1001);
        assert_eq!(parsed.login_name, "alice@example.com");
        assert_eq!(parsed.display_name, "Alice");
        assert_eq!(parsed.node_id, "node-abc");
        assert_eq!(parsed.node_name, "studio-mac.tail.ts.net");
    }
}
