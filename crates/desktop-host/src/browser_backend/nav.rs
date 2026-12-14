//! 面板地址输入规范化纯函数（从原短连接模块收敛，导航逻辑已移至 [`super::driver`]）。

/// 地址栏输入规范化：无 scheme 时补 `https://`。
///
/// - 已带合法 scheme（如 `http(s)://` / `file://` / `about:`）原样返回；
/// - `localhost:3000` / `127.0.0.1:8080` 这类 `host:port` 补 `https://`；
/// - 其余域名与路径统一补 `https://`。
pub fn normalize_url(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some((scheme, rest)) = trimmed.split_once(':') {
        let valid_scheme = !scheme.is_empty()
            && scheme
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        let port_like = rest
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|head| !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()));
        if valid_scheme && !port_like {
            return trimmed.to_string();
        }
    }
    format!("https://{trimmed}")
}

/// 归一化用户输入 URL 并按当前浏览器安全策略校验是否允许访问。
pub(crate) fn normalize_and_validate_url(
    raw_url: &str,
    policy: &crate::domain::browser::policy::BrowserPolicyConfig,
) -> Result<String, String> {
    let url = normalize_url(raw_url);
    if url.is_empty() {
        return Err("地址为空，无法导航".to_string());
    }
    if let crate::domain::browser::policy::UrlPolicyVerdict::Deny(reason) =
        crate::domain::browser::policy::evaluate_url_policy(&url, policy)
    {
        return Err(reason);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_url_adds_https_to_bare_domains() {
        assert_eq!(normalize_url("example.com"), "https://example.com");
        assert_eq!(
            normalize_url("  example.com/path?q=1 "),
            "https://example.com/path?q=1"
        );
        assert_eq!(normalize_url("localhost"), "https://localhost");
    }

    #[test]
    fn normalize_url_keeps_existing_scheme() {
        assert_eq!(
            normalize_url("https://example.com/a?b=1"),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            normalize_url("http://localhost:3000/app"),
            "http://localhost:3000/app"
        );
        assert_eq!(normalize_url("about:blank"), "about:blank");
    }

    #[test]
    fn normalize_url_does_not_treat_host_port_as_scheme() {
        assert_eq!(normalize_url("localhost:3000"), "https://localhost:3000");
        assert_eq!(normalize_url("127.0.0.1:8080"), "https://127.0.0.1:8080");
    }

    #[test]
    fn normalize_and_validate_url_allows_bare_domain_like_bing_and_blocks_unsafe_schemes() {
        let policy = crate::domain::browser::policy::BrowserPolicyConfig::default();
        assert_eq!(
            normalize_and_validate_url("bing.com", &policy).expect("裸域名应补齐 https 并放行"),
            "https://bing.com"
        );
        assert!(normalize_and_validate_url("   ", &policy).is_err());
        assert!(normalize_and_validate_url("javascript:alert(1)", &policy).is_err());
    }
}
