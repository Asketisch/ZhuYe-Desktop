//! `tailscale` 领域单测：验证状态解析、同用户过滤排序、优雅降级与建议主机推导。

use super::*;

#[test]
fn suggested_host_uses_dns_name_first() {
    let mut s = degraded(None, "x".into());
    s.dns_name = Some("node.tail.net".into());
    s.ipv4 = vec!["100.64.0.1".into()];
    assert_eq!(
        derive_suggested_host(&s),
        Some(format!("node.tail.net:{}", DEFAULT_DAEMON_PORT))
    );
}

#[test]
fn suggested_host_falls_back_to_ipv4() {
    let mut s = degraded(None, "x".into());
    s.ipv4 = vec!["100.64.0.1".into()];
    assert_eq!(
        derive_suggested_host(&s),
        Some(format!("100.64.0.1:{}", DEFAULT_DAEMON_PORT))
    );
}

#[test]
fn suggested_host_none_without_name_or_ip() {
    let s = degraded(None, "x".into());
    assert_eq!(derive_suggested_host(&s), None);
}

#[test]
fn degraded_status_carries_message_and_disables_installed() {
    let s = degraded(Some("1.78.0".into()), "tailscale missing".into());
    assert!(!s.installed);
    assert!(!s.running);
    assert_eq!(s.version.as_deref(), Some("1.78.0"));
    assert_eq!(s.message.as_deref(), Some("tailscale missing"));
    assert!(s.self_user.is_none());
    assert!(s.peers.is_empty());
}

#[test]
fn parses_self_user_and_sorts_same_user_online_peers_first() {
    let json = serde_json::json!({
        "BackendState": "Running",
        "MagicDNSSuffix": "tailnet-123.ts.net",
        "Self": {
            "ID": "node-self",
            "HostName": "macbook",
            "DNSName": "macbook.tailnet-123.ts.net.",
            "UserID": 1001,
            "TailscaleIPs": ["100.80.1.10", "fd7a:115c:a1e0::1"]
        },
        "User": {
            "1001": {
                "ID": 1001,
                "LoginName": "alice@example.com",
                "DisplayName": "Alice",
                "ProfilePicURL": "https://example.com/a.png"
            },
            "2002": {
                "ID": 2002,
                "LoginName": "bob@example.com",
                "DisplayName": "Bob"
            }
        },
        "Peer": {
            "k-other": {
                "ID": "node-bob",
                "HostName": "bob-box",
                "DNSName": "bob-box.tailnet-123.ts.net.",
                "OS": "linux",
                "UserID": 2002,
                "TailscaleIPs": ["100.80.2.2"],
                "Online": true,
                "Active": false
            },
            "k-offline": {
                "ID": "node-off",
                "HostName": "alpha-off",
                "DNSName": "alpha-off.tailnet-123.ts.net.",
                "OS": "windows",
                "UserID": 1001,
                "TailscaleIPs": ["100.80.1.11"],
                "Online": false,
                "Active": false
            },
            "k-online": {
                "ID": "node-linux",
                "HostName": "dev-linux",
                "DNSName": "dev-linux.tailnet-123.ts.net.",
                "OS": "linux",
                "UserID": 1001,
                "TailscaleIPs": ["100.80.1.12"],
                "Online": true,
                "Active": true,
                "sshHostKeys": ["ssh-ed25519 AAAA"]
            }
        }
    });
    let st = parse_status_json(&serde_json::to_vec(&json).unwrap(), Some("1.78.0".into())).unwrap();
    assert!(st.running);
    assert_eq!(st.self_node_id.as_deref(), Some("node-self"));
    assert_eq!(st.ipv4, vec!["100.80.1.10"]);
    let user = st.self_user.as_ref().unwrap();
    assert_eq!(user.user_id, 1001);
    assert_eq!(user.login_name, "alice@example.com");
    assert_eq!(user.display_name, "Alice");
    assert_eq!(st.peers.len(), 3);
    assert_eq!(st.peers[0].host_name, "dev-linux");
    assert!(st.peers[0].is_same_user && st.peers[0].online && st.peers[0].has_ssh_host_keys);
    assert_eq!(st.peers[1].host_name, "alpha-off");
    assert!(st.peers[1].is_same_user && !st.peers[1].online);
    assert_eq!(st.peers[2].host_name, "bob-box");
    assert!(!st.peers[2].is_same_user);
}

#[tokio::test]
async fn detect_returns_status_without_panicking() {
    let s = detect().await;
    let _ = s.suggested_remote_host;
    if !s.installed {
        assert!(s.message.is_some());
    }
}

#[tokio::test]
async fn daemon_command_preview_mentions_default_port() {
    let s = daemon_command_preview().await;
    assert!(s.contains(&DEFAULT_DAEMON_PORT.to_string()));
}
