//! 浏览器安全策略引擎：URL 策略、Parked Op 高危分级、文件上传门控与下载受控路由。

use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};

use url::{Host, Url};
use zhuye_protocol::{PermissionMode, RiskLevel};

/// 允许的导航协议列表（默认拒绝 `javascript:`、`data:`、`chrome:` 等高危协议）。
const ALLOWED_SCHEMES: &[&str] = &["http", "https", "about"];

/// 敏感业务关键词（触发高危 Parked Op 人工确认）。
const SENSITIVE_HOST_OR_PATH_KEYWORDS: &[&str] = &[
    "checkout", "payment", "billing", "pay.", "oauth", "signin", "login", "auth.", "admin",
    "console.", "delete", "transfer",
];

/// 云厂商元数据与链路本地保留地址（严格拦截防 SSRF 探测）。
const BLOCKED_METADATA_HOSTS: &[&str] = &[
    "metadata.google.internal",
    "metadata.goog",
    "169.254.169.254",
    "100.100.100.200",
];

/// 浏览器安全策略配置快照（可从 `[sandbox]` 网络白名单及宿主配置派生）。
#[derive(Debug, Clone, Default)]
pub struct BrowserPolicyConfig {
    /// 可选允许域名白名单（非空且 `strict_network = true` 时仅放行命中域）。
    pub allowlist: Vec<String>,
    /// 域名黑名单。
    pub denylist: Vec<String>,
    /// 是否启用严格白名单模式（仍保留本机回环开发端口访问）。
    pub strict_allowlist: bool,
    /// 是否允许受控 `file://` 本地预览。
    pub allow_local_file_scheme: bool,
}

/// URL 安全策略评估结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlPolicyVerdict {
    /// 本地回环开发服务或空白页：常规安全级别。
    AllowLocal,
    /// 允许访问的外部站点。
    AllowExternal {
        /// 是否属于敏感高危域（首次导航/关键交互需弹窗确认）。
        sensitive: bool,
    },
    /// 明确拒绝导航，附原因说明。
    Deny(String),
}

/// 对目标浏览器操作评估所需的权限模式与风险等级（用于对齐 `ApprovalGate` Parked Op）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionRiskAssessment {
    /// 推荐工具动作权限。
    pub permission: PermissionMode,
    /// 风险等级（`RiskLevel::High` 时即使 `AutoApprove` 也会弹出审批确认）。
    pub risk: RiskLevel,
}

/// 评估给定 URL 是否允许被浏览器打开及是否需要高危确认。
pub fn evaluate_url_policy(raw_url: &str, cfg: &BrowserPolicyConfig) -> UrlPolicyVerdict {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return UrlPolicyVerdict::Deny("目标 URL 不能为空".to_string());
    }
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return UrlPolicyVerdict::AllowLocal;
    }

    let parsed = match Url::parse(trimmed) {
        Ok(u) => u,
        Err(err) => return UrlPolicyVerdict::Deny(format!("URL 解析失败: {err}")),
    };

    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme == "file" {
        return if cfg.allow_local_file_scheme {
            UrlPolicyVerdict::AllowLocal
        } else {
            UrlPolicyVerdict::Deny("安全策略禁止直接导航至 file:// 本地文件 URL".to_string())
        };
    }
    if !ALLOWED_SCHEMES.contains(&scheme.as_str()) || scheme == "about" {
        return UrlPolicyVerdict::Deny(format!("安全策略禁止不安全协议: {scheme}:"));
    }

    let Some(host) = parsed.host() else {
        return UrlPolicyVerdict::Deny("URL 缺少有效主机名".to_string());
    };
    let host_str = match host {
        Host::Domain(d) => d.to_ascii_lowercase(),
        Host::Ipv4(ip) => ip.to_string(),
        Host::Ipv6(ip) => ip.to_string(),
    };

    if BLOCKED_METADATA_HOSTS.contains(&host_str.as_str()) {
        return UrlPolicyVerdict::Deny(format!("安全策略禁止访问云元数据端点: {host_str}"));
    }

    let is_loopback = is_loopback_host(&host);
    if !is_loopback && is_private_non_loopback_host(&host) {
        return UrlPolicyVerdict::Deny(format!("安全策略禁止探测私有内网地址: {host_str}"));
    }

    if domain_matches_any(&host_str, &cfg.denylist) {
        return UrlPolicyVerdict::Deny(format!("目标域名处于拒绝名单中: {host_str}"));
    }

    if is_loopback {
        return UrlPolicyVerdict::AllowLocal;
    }

    if cfg.strict_allowlist && !domain_matches_any(&host_str, &cfg.allowlist) {
        return UrlPolicyVerdict::Deny(format!("严格白名单模式已启用，未放行外部域名: {host_str}"));
    }

    let lower_full = trimmed.to_ascii_lowercase();
    let sensitive = SENSITIVE_HOST_OR_PATH_KEYWORDS
        .iter()
        .any(|kw| host_str.contains(kw) || lower_full.contains(kw));
    UrlPolicyVerdict::AllowExternal { sensitive }
}

/// 根据 URL 评估导航或交互操作的权限与风险级别。
pub fn assess_navigation_risk(url: &str, cfg: &BrowserPolicyConfig) -> ActionRiskAssessment {
    match evaluate_url_policy(url, cfg) {
        UrlPolicyVerdict::AllowLocal => ActionRiskAssessment {
            permission: PermissionMode::Auto,
            risk: RiskLevel::Medium,
        },
        UrlPolicyVerdict::AllowExternal { sensitive: true } => ActionRiskAssessment {
            permission: PermissionMode::Prompt,
            risk: RiskLevel::High,
        },
        UrlPolicyVerdict::AllowExternal { sensitive: false } => ActionRiskAssessment {
            permission: PermissionMode::Auto,
            risk: RiskLevel::Medium,
        },
        UrlPolicyVerdict::Deny(_) => ActionRiskAssessment {
            permission: PermissionMode::Deny,
            risk: RiskLevel::High,
        },
    }
}

/// 评估页面交互动作（`click` / `fill` / `upload` / `eval`）是否触发高危 Parked Op。
pub fn assess_interaction_risk(
    action: &str,
    current_url: &str,
    target_hint: Option<&str>,
    cfg: &BrowserPolicyConfig,
) -> ActionRiskAssessment {
    if matches!(action, "upload" | "upload_file" | "set_files" | "eval") {
        return ActionRiskAssessment {
            permission: PermissionMode::Prompt,
            risk: RiskLevel::High,
        };
    }
    let hint = target_hint.unwrap_or("").to_ascii_lowercase();
    let sensitive_hint = [
        "password",
        "支付",
        "付款",
        "提交订单",
        "submit",
        "checkout",
        "delete",
    ]
    .iter()
    .any(|kw| hint.contains(kw));
    if sensitive_hint {
        return ActionRiskAssessment {
            permission: PermissionMode::Prompt,
            risk: RiskLevel::High,
        };
    }
    if let UrlPolicyVerdict::AllowExternal { sensitive: true } =
        evaluate_url_policy(current_url, cfg)
        && matches!(action, "click" | "fill" | "type" | "press")
    {
        return ActionRiskAssessment {
            permission: PermissionMode::Prompt,
            risk: RiskLevel::High,
        };
    }
    ActionRiskAssessment {
        permission: PermissionMode::Auto,
        risk: RiskLevel::Medium,
    }
}

/// 计算受控浏览器下载落盘目录（不落用户真实 Downloads，避免意外污染）。
pub fn controlled_download_dir(
    workspace: Option<&Path>,
    data_home: &Path,
    session_id: Option<&str>,
) -> PathBuf {
    let sid = sanitize_filename(session_id.unwrap_or("default"));
    match workspace.filter(|p| !p.as_os_str().is_empty()) {
        Some(ws) => ws.join(".zhuye").join("downloads").join(sid),
        None => data_home.join("downloads").join(sid),
    }
}

/// 根据建议文件名解析受控目录内的安全最终路径（严格消除路径穿越）。
pub fn resolve_download_path(base_dir: &Path, suggested_filename: &str) -> PathBuf {
    let clean = sanitize_filename(suggested_filename);
    let final_name = if clean.is_empty() {
        "download.bin".to_string()
    } else {
        clean
    };
    base_dir.join(final_name)
}

/// 校验待上传至网页 `<input type="file">` 的文件路径安全边界（限定工作区内并拦截系统敏感目录与凭据文件）。
pub fn validate_upload_files(
    raw_paths: &[String],
    workspace: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    if raw_paths.is_empty() {
        return Err("upload_file 至少需要一个文件路径".into());
    }
    let ws_raw = workspace
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "安全策略禁止在未打开工作区时向网页上传文件".to_string())?;
    let ws_canon = ws_raw
        .canonicalize()
        .map_err(|e| format!("当前工作区路径不可规范化: {e}"))?;
    let mut out = Vec::with_capacity(raw_paths.len());
    for raw in raw_paths {
        let candidate = Path::new(raw.trim());
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            ws_canon.join(candidate)
        };
        let canonical = joined
            .canonicalize()
            .map_err(|e| format!("待上传文件不可读 ({raw}): {e}"))?;
        if !canonical.is_file() {
            return Err(format!("只能上传常规文件（不支持目录）: {raw}"));
        }
        // Windows 路径分隔符统一归一化为 `/` 再做黑名单前缀匹配，避免 `\.ssh\` 绕过。
        let lower = canonical
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        for forbidden in [
            "/.ssh/",
            "/.gnupg/",
            "/.aws/",
            "/.kube/",
            "/.config/gcloud/",
            "/.docker/config.json",
            "/.git-credentials",
            "/.netrc",
            "/.npmrc",
            "/.pypirc",
            "/.zhuye/secrets",
            "/.zhuye/config.toml",
            "/.zhuye/.machine.key",
            "/.env",
            "/library/keychains/",
            "/etc/shadow",
            "/etc/passwd",
            "/etc/sudoers",
        ] {
            if lower.contains(forbidden) {
                return Err(format!("安全策略禁止向网页上传敏感目录文件: {raw}"));
            }
        }
        if !canonical.starts_with(&ws_canon) {
            return Err(format!("安全策略禁止向网页上传工作区外文件: {raw}"));
        }
        out.push(canonical);
    }
    Ok(out)
}

fn sanitize_filename(raw: &str) -> String {
    let leaf = Path::new(raw)
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .next_back()
        .unwrap_or("");
    leaf.chars()
        .filter(|c| !matches!(c, '/' | '\\' | '\0' | ':'))
        .collect::<String>()
        .trim()
        .to_string()
}

fn is_loopback_host(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(d) => d.eq_ignore_ascii_case("localhost") || d.ends_with(".localhost"),
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => {
            ip.is_loopback() || ip.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

pub(crate) fn is_private_non_loopback_host(host: &Host<&str>) -> bool {
    let ip: IpAddr = match host {
        Host::Ipv4(v4) => IpAddr::V4(*v4),
        Host::Ipv6(v6) => IpAddr::V6(*v6),
        Host::Domain(d) => {
            let lower = d.to_ascii_lowercase();
            return lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower == "metadata.google.internal"
                || lower == "metadata.goog";
        }
    };
    is_private_non_loopback_ip(ip)
}

fn is_private_non_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 0
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return !v4.is_loopback() && is_private_non_loopback_ip(IpAddr::V4(v4));
            }
            v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
                || v6.is_unspecified()
        }
    }
}

fn domain_matches_any(host: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|raw| {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() || lower == "*" {
            return false;
        }
        if let Some(suffix) = lower.strip_prefix("*.") {
            !suffix.is_empty() && !suffix.starts_with('.') && host.ends_with(&format!(".{suffix}"))
        } else {
            host == lower || host.ends_with(&format!(".{lower}"))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_policy_blocks_unsafe_schemes_and_metadata_allows_localhost() {
        let cfg = BrowserPolicyConfig::default();
        assert_eq!(
            evaluate_url_policy("http://localhost:3000/dashboard", &cfg),
            UrlPolicyVerdict::AllowLocal
        );
        assert_eq!(
            evaluate_url_policy("http://127.0.0.1:8080/", &cfg),
            UrlPolicyVerdict::AllowLocal
        );
        assert!(matches!(
            evaluate_url_policy("javascript:alert(1)", &cfg),
            UrlPolicyVerdict::Deny(_)
        ));
        assert!(matches!(
            evaluate_url_policy("file:///etc/passwd", &cfg),
            UrlPolicyVerdict::Deny(_)
        ));
        assert!(matches!(
            evaluate_url_policy("http://169.254.169.254/latest/meta-data", &cfg),
            UrlPolicyVerdict::Deny(_)
        ));
        assert!(matches!(
            evaluate_url_policy("http://10.0.0.5/admin", &cfg),
            UrlPolicyVerdict::Deny(_)
        ));
    }

    #[test]
    fn url_policy_marks_sensitive_domains_and_enforces_strict_allowlist() {
        let cfg = BrowserPolicyConfig {
            allowlist: vec!["example.com".into()],
            denylist: vec!["evil.example.com".into()],
            strict_allowlist: true,
            allow_local_file_scheme: false,
        };
        assert_eq!(
            evaluate_url_policy("https://docs.example.com/guide", &cfg),
            UrlPolicyVerdict::AllowExternal { sensitive: false }
        );
        assert_eq!(
            evaluate_url_policy("https://login.example.com/oauth", &cfg),
            UrlPolicyVerdict::AllowExternal { sensitive: true }
        );
        assert!(matches!(
            evaluate_url_policy("https://evil.example.com", &cfg),
            UrlPolicyVerdict::Deny(_)
        ));
        assert!(matches!(
            evaluate_url_policy("https://other.org", &cfg),
            UrlPolicyVerdict::Deny(_)
        ));
        // 严格白名单模式下本地开发服务仍允许。
        assert_eq!(
            evaluate_url_policy("http://localhost:5173", &cfg),
            UrlPolicyVerdict::AllowLocal
        );
    }

    #[test]
    fn download_path_neutralizes_traversal() {
        let base = Path::new("/tmp/ws/.zhuye/downloads/s1");
        assert_eq!(
            resolve_download_path(base, "../../etc/passwd"),
            base.join("passwd")
        );
        assert_eq!(
            resolve_download_path(base, "report-2026.pdf"),
            base.join("report-2026.pdf")
        );
    }
}
