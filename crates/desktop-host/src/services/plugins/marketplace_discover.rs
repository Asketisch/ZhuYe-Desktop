//! GitHub Topic 插件市场加速发现（未配置私有 Token 时优先无凭据经 `gh-proxy.com` 中转，失败回退上游直连）。

use serde::{Deserialize, Serialize};

use crate::domain::download_mirrors::{
    DownloadAccelerationOptions, resolve_github_api_candidates_with_mode,
};
use crate::error::{HostError, HostResult};

/// GitHub Topic 发现的市场候选条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredMarketplaceInfo {
    pub full_name: String,
    pub html_url: String,
    pub description: Option<String>,
    pub stars: u64,
    pub topics: Vec<String>,
}

#[derive(Deserialize)]
struct SearchResponse {
    items: Vec<SearchItem>,
}

#[derive(Deserialize)]
struct SearchItem {
    full_name: String,
    html_url: String,
    #[serde(default)]
    description: Option<String>,
    stargazers_count: u64,
    #[serde(default)]
    topics: Vec<String>,
}

/// 发现 GitHub 上标注指定 topic（默认 `zhuye-plugin`）的插件市场仓库。
pub async fn discover_plugin_marketplaces(
    topic: Option<&str>,
    limit: Option<usize>,
) -> HostResult<Vec<DiscoveredMarketplaceInfo>> {
    let t = topic
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(zhuye_plugin::marketplace::DEFAULT_PLUGIN_TOPIC);
    let max_items = limit.unwrap_or(20).clamp(1, 100);
    let has_token = std::env::var("ZHUYE_GITHUB_TOKEN")
        .ok()
        .is_some_and(|v| !v.trim().is_empty());

    // 私有 Token 绝不经过公共代理中转；仅匿名公开查询优先走 `gh-proxy.com` 并按策略回退直连。
    if !has_token {
        let accel = crate::services::download::global_accel_options();
        if let Ok(items) = discover_via_candidates(
            t,
            max_items,
            "https://api.github.com/search/repositories",
            &accel,
        )
        .await
        {
            return Ok(items);
        }
    }

    let items = zhuye_plugin::marketplace::discover_by_topic(t, max_items)
        .await
        .map_err(|e| HostError {
            msg: format!("搜索 GitHub topic '{t}' 失败: {e}"),
        })?;
    Ok(items
        .into_iter()
        .map(|d| DiscoveredMarketplaceInfo {
            full_name: d.full_name,
            html_url: d.html_url,
            description: d.description,
            stars: d.stars,
            topics: d.topics,
        })
        .collect())
}

async fn discover_via_candidates(
    topic: &str,
    max_items: usize,
    search_base: &str,
    accel: &DownloadAccelerationOptions,
) -> HostResult<Vec<DiscoveredMarketplaceInfo>> {
    let api_url = reqwest::Url::parse_with_params(
        search_base,
        &[
            ("q", format!("topic:{topic}")),
            ("per_page", max_items.to_string()),
        ],
    )
    .map_err(|e| HostError {
        msg: format!("构造 GitHub 搜索地址失败: {e}"),
    })?;
    let cands = resolve_github_api_candidates_with_mode(api_url.as_str(), accel);
    let client = crate::http_client::quick_15s();
    let mut last_err = String::from("无可用候选源");
    for cand in cands {
        let resp = match client
            .get(&cand.url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("{} -> {e}", cand.label);
                continue;
            }
        };
        if !resp.status().is_success() {
            last_err = format!("{} -> HTTP {}", cand.label, resp.status());
            continue;
        }
        let Ok(bytes) = resp.bytes().await else {
            last_err = format!("{} -> 读取响应失败", cand.label);
            continue;
        };
        if bytes.len() > 4 * 1024 * 1024 {
            last_err = format!("{} -> 响应超过大小限制", cand.label);
            continue;
        }
        if let Ok(parsed) = serde_json::from_slice::<SearchResponse>(&bytes) {
            return Ok(parsed
                .items
                .into_iter()
                .map(|i| DiscoveredMarketplaceInfo {
                    full_name: i.full_name,
                    html_url: i.html_url,
                    description: i.description.filter(|d| !d.trim().is_empty()),
                    stars: i.stargazers_count,
                    topics: i.topics,
                })
                .collect());
        }
        last_err = format!("{} -> JSON 解析失败", cand.label);
    }
    Err(HostError {
        msg: format!("搜索 GitHub topic '{topic}' 失败: {last_err}"),
    })
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::domain::download_mirrors::MirrorMode;

    #[tokio::test]
    async fn discover_via_candidates_succeeds_from_proxy_endpoint() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/search/repositories"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{
                    "full_name": "Asketisch/demo-plugin-mkt",
                    "html_url": "https://github.com/Asketisch/demo-plugin-mkt",
                    "description": "Demo marketplace",
                    "stargazers_count": 42,
                    "topics": ["zhuye-plugin"]
                }]
            })))
            .mount(&server)
            .await;

        let items = discover_via_candidates(
            "zhuye-plugin",
            10,
            &format!("{}/search/repositories", server.uri()),
            &DownloadAccelerationOptions {
                mode: MirrorMode::DirectFirst,
                custom_mirror: None,
            },
        )
        .await
        .expect("topic discovery should parse GitHub search JSON");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].full_name, "Asketisch/demo-plugin-mkt");
        assert_eq!(items[0].stars, 42);
    }
}
