//! 本地回环开发端口扫描与日志端口提取服务（UI 无关）。

use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// 常用开发服务器默认端口集合。
pub const DEFAULT_DEV_PORTS: [u16; 12] = [
    3000, 3001, 4000, 4173, 4200, 5000, 5173, 8000, 8080, 8081, 8888, 9000,
];

/// 单端口回环探测结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortProbe {
    pub port: u16,
    pub open: bool,
    pub url: String,
}

/// 从终端或日志文本中提取 `localhost:<port>` / `127.0.0.1:<port>`。
pub fn extract_ports_from_text(text: &str) -> Vec<u16> {
    const PATTERNS: [&str; 2] = ["localhost:", "127.0.0.1:"];
    let mut out = std::collections::BTreeSet::new();
    for line in text.lines() {
        for pat in PATTERNS {
            let mut rest = line;
            while let Some(idx) = rest.find(pat) {
                let after = &rest[idx + pat.len()..];
                let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(port) = digits.parse::<u16>()
                    && port > 0
                {
                    out.insert(port);
                }
                let step = if digits.is_empty() {
                    after.chars().next().map_or(0, char::len_utf8)
                } else {
                    digits.len()
                };
                if step == 0 {
                    break;
                }
                rest = &after[step..];
            }
        }
    }
    out.into_iter().collect()
}

/// 探测单个本机回环端口是否正在监听（200ms 超时）。
pub fn probe_port(port: u16) -> bool {
    TcpStream::connect_timeout(
        &std::net::SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_millis(200),
    )
    .is_ok()
}

/// 扫描候选端口与默认 dev 端口。
pub fn scan_ports(candidates: &[u16], extra_from_output: &[u16]) -> Vec<PortProbe> {
    let mut all: std::collections::BTreeSet<u16> = candidates.iter().copied().collect();
    all.extend(extra_from_output.iter().copied());
    if all.is_empty() {
        all.extend(DEFAULT_DEV_PORTS);
    }
    all.into_iter()
        .map(|port| PortProbe {
            port,
            open: probe_port(port),
            url: format!("http://127.0.0.1:{port}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_ports_deduplicates_localhost_and_loopback() {
        let log =
            "Local: http://localhost:5173/\nAPI: http://127.0.0.1:8080/health\nDup: localhost:5173";
        assert_eq!(extract_ports_from_text(log), vec![5173, 8080]);
    }

    #[test]
    fn extract_ports_handles_eol_and_utf8_without_panic() {
        assert_eq!(extract_ports_from_text("localhost:"), Vec::<u16>::new());
        assert_eq!(extract_ports_from_text("127.0.0.1:"), Vec::<u16>::new());
        assert_eq!(extract_ports_from_text("localhost:中文"), Vec::<u16>::new());
        assert_eq!(
            extract_ports_from_text("127.0.0.1:（待定） http://localhost:5173/app"),
            vec![5173]
        );
    }
}
