//! 入站 Deep Link（`zhuye://ext/<plugin-id>/<path>?...`）解析、校验与分发。

use std::collections::BTreeMap;

use gpui_kit::App;
use zhuye_desktop_host::services;
use zhuye_plugin_api::{DesktopEvent, is_valid_plugin_slug};

use crate::app::HostRuntime;
use crate::stores::PluginUiStore;

/// 解析后的桌面插件深链目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPluginDeepLink {
    pub plugin_id: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
}

/// 严格解析 `zhuye://ext/<plugin-id>/<path>?k=v` 深链。
pub fn parse_plugin_deep_link(raw: &str) -> Option<ParsedPluginDeepLink> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    // 拦截 url::Url::parse 归一化前的路径穿越序列，防止 `zhuye://ext/../evil` 被折叠成合法插件 ID。
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains("..")
        || trimmed.contains('\\')
        || lower.contains("%2e%2e")
        || lower.contains("%2e.")
        || lower.contains(".%2e")
        || lower.contains("%5c")
    {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "zhuye" || parsed.host_str() != Some("ext") {
        return None;
    }
    let path_trimmed = parsed.path().trim_start_matches('/');
    // 进一步校验解码后的路径段（兼容双重编码 %252e），防止绕过前缀匹配。
    if has_traversal_segment(path_trimmed) {
        return None;
    }
    let (plugin_id, rest) = match path_trimmed.split_once('/') {
        Some((p, r)) => (p, format!("/{r}")),
        None => (path_trimmed, "/".to_string()),
    };
    if !is_valid_plugin_slug(plugin_id) {
        return None;
    }
    let mut query = BTreeMap::new();
    for (k, v) in parsed.query_pairs() {
        query.insert(k.into_owned(), v.into_owned());
    }
    Some(ParsedPluginDeepLink {
        plugin_id: plugin_id.to_string(),
        path: rest,
        query,
    })
}

fn has_traversal_segment(path: &str) -> bool {
    let mut cur = path.to_string();
    for _ in 0..2 {
        for seg in cur.split('/') {
            if seg == "." || seg == ".." || seg.contains('\\') {
                return true;
            }
        }
        let next = percent_decode_lossy(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    cur.split('/')
        .any(|seg| seg == "." || seg == ".." || seg.contains('\\'))
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// 匹配已登记的 `uri_handlers` 并仅向目标 WASM 插件派发 `UriOpened` 事件。
pub fn handle_plugin_deep_link(raw: &str, cx: &mut App) -> bool {
    let Some(link) = parse_plugin_deep_link(raw) else {
        return false;
    };
    let handler_cmd = PluginUiStore::handle(cx).and_then(|h| {
        let store = h.read(cx);
        let snap = store
            .plugins
            .iter()
            .find(|p| p.plugin_id == link.plugin_id)?;
        snap.contributes
            .uri_handlers
            .iter()
            .find(|u| path_matches_prefix(&link.path, &u.path_prefix))
            .map(|u| u.command.clone())
    });
    let Some(command_id) = handler_cmd else {
        tracing::warn!(plugin = %link.plugin_id, path = %link.path, "未找到匹配的插件 Deep Link 处理器");
        return false;
    };
    let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
        return false;
    };
    let pid = link.plugin_id.clone();
    let path = link.path.clone();
    let query = link.query.clone();
    cx.spawn(async move |_| {
        let _ = host
            .spawn_agent(|agent| async move {
                services::desktop_plugins::dispatch_desktop_event_to_plugin(
                    &agent,
                    &pid,
                    DesktopEvent::UriOpened {
                        path: path.clone(),
                        query: query.clone(),
                    },
                )
                .await;
                let _ = services::desktop_plugins::invoke_desktop_command(
                    &agent,
                    &pid,
                    &command_id,
                    serde_json::json!({ "path": path, "query": query }),
                )
                .await;
            })
            .await;
    })
    .detach();
    true
}

fn path_matches_prefix(path: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return false;
    }
    if prefix.ends_with('/') {
        path.starts_with(prefix)
    } else {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_malformed_deep_links() {
        let ok = parse_plugin_deep_link("zhuye://ext/quick-notes/open?id=42").expect("valid");
        assert_eq!(ok.plugin_id, "quick-notes");
        assert_eq!(ok.path, "/open");
        assert_eq!(ok.query.get("id").map(String::as_str), Some("42"));

        assert!(parse_plugin_deep_link("https://evil.com/ext/a/b").is_none());
        assert!(parse_plugin_deep_link("zhuye://ext/../evil").is_none());
        assert!(parse_plugin_deep_link("zhuye://ext/%2e%2e/evil").is_none());
        assert!(parse_plugin_deep_link("zhuye://ext/%2e./evil").is_none());
        assert!(parse_plugin_deep_link("zhuye://ext/.%2e/evil").is_none());
        assert!(parse_plugin_deep_link("zhuye://ext/quick-notes/%252e%252e/admin").is_none());
        assert!(parse_plugin_deep_link("zhuye://ext/quick-notes/a%5cb").is_none());
        assert!(parse_plugin_deep_link("zhuye://other/a/b").is_none());
    }

    #[test]
    fn path_prefix_matching_enforces_segment_boundary() {
        assert!(path_matches_prefix("/open", "/open"));
        assert!(path_matches_prefix("/open/item", "/open"));
        assert!(!path_matches_prefix("/open-evil", "/open"));
        assert!(path_matches_prefix("/open/", "/open/"));
        assert!(path_matches_prefix("/open/item", "/open/"));
        assert!(!path_matches_prefix("/open", "/open/"));
        assert!(!path_matches_prefix("/open-evil", "/open/"));
        assert!(path_matches_prefix("/anything", "/"));
        assert!(!path_matches_prefix("/open", ""));
    }
}
