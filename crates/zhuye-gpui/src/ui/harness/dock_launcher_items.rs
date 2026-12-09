//! 右侧栏空白「新标签页」启动器条目元数据、URL 识别与模糊检索聚合逻辑。

use gpui_kit::App;
use gpui_kit::component::IconName;
use zhuye_desktop_host::services::files::DirEntry;

use crate::i18n::{Locale, t as t_static};
use crate::stores::DockTabKind;
use crate::ui::fuzzy::{best_fuzzy_score, fuzzy_rank};
use crate::ui::primitives::tr;

/// 启动器可触发的动作类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LauncherAction {
    OpenTab(DockTabKind),
    OpenTerminal,
}

/// 启动器卡片静态元数据定义。
#[derive(Clone)]
pub(crate) struct LauncherEntry {
    pub(crate) id: &'static str,
    pub(crate) label_key: &'static str,
    pub(crate) desc_key: &'static str,
    pub(crate) icon: IconName,
    pub(crate) keywords: &'static [&'static str],
    pub(crate) action: LauncherAction,
}

/// 启动器 8 项对称网格目录（7 个右侧栏面板 + 底部终端快捷入口）。
pub(crate) fn launcher_entries() -> &'static [LauncherEntry] {
    &[
        LauncherEntry {
            id: "inspector",
            label_key: "inspector.title",
            desc_key: "harness.launcher.inspectorDesc",
            icon: IconName::Inspector,
            keywords: &["inspector", "context", "usage", "tokens", "todo", "mcp"],
            action: LauncherAction::OpenTab(DockTabKind::Inspector),
        },
        LauncherEntry {
            id: "files",
            label_key: "nav.files",
            desc_key: "harness.launcher.filesDesc",
            icon: IconName::Folder,
            keywords: &["files", "tree", "code", "preview", "open"],
            action: LauncherAction::OpenTab(DockTabKind::Files),
        },
        LauncherEntry {
            id: "browser",
            label_key: "bottom.browser",
            desc_key: "harness.launcher.browserDesc",
            icon: IconName::Globe,
            keywords: &["browser", "web", "url", "preview", "localhost"],
            action: LauncherAction::OpenTab(DockTabKind::Browser),
        },
        LauncherEntry {
            id: "review",
            label_key: "inspector.tab.diff",
            desc_key: "harness.launcher.reviewDesc",
            icon: IconName::FileText,
            keywords: &["review", "diff", "git", "changes"],
            action: LauncherAction::OpenTab(DockTabKind::Review),
        },
        LauncherEntry {
            id: "terminal",
            label_key: "bottom.terminal",
            desc_key: "harness.launcher.terminalDesc",
            icon: IconName::SquareTerminal,
            keywords: &["terminal", "shell", "pty", "console", "cmd"],
            action: LauncherAction::OpenTerminal,
        },
        LauncherEntry {
            id: "agents",
            label_key: "harness.corner.subagents.title",
            desc_key: "harness.launcher.agentsDesc",
            icon: IconName::Bot,
            keywords: &["agents", "subagents", "worker", "child"],
            action: LauncherAction::OpenTab(DockTabKind::Agents),
        },
        LauncherEntry {
            id: "leaderboards",
            label_key: "leaderboards.tabTitle",
            desc_key: "harness.launcher.leaderboardsDesc",
            icon: IconName::ChartPie,
            keywords: &["leaderboards", "models", "ranking", "cost", "benchmark"],
            action: LauncherAction::OpenTab(DockTabKind::Leaderboards),
        },
        LauncherEntry {
            id: "plan",
            label_key: "plan.title",
            desc_key: "harness.launcher.planDesc",
            icon: IconName::BookOpen,
            keywords: &["plan", "draft", "approval"],
            action: LauncherAction::OpenTab(DockTabKind::Plan),
        },
    ]
}

/// 搜索框实时匹配的候选条目（URL 直达 / 面板 / 工作区文件）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LauncherHit {
    Url {
        url: String,
    },
    Tool {
        entry_idx: usize,
        title: String,
        desc: String,
    },
    File {
        name: String,
        rel_path: String,
        full_path: String,
    },
}

/// 常见源码与文档扩展名（避免把 `main.rs`、`Cargo.toml` 误判为域名 URL）。
const NON_URL_EXTS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "toml", "yaml", "yml", "md", "txt",
    "lock", "css", "scss", "html", "xml", "svg", "png", "jpg", "jpeg", "gif", "webp", "ico", "py",
    "go", "java", "kt", "swift", "c", "cpp", "h", "hpp", "sh", "zsh", "bash", "ps1", "bat", "sql",
    "csv", "log", "env", "bak", "tmp", "wasm",
];

fn valid_port(port_str: &str) -> bool {
    !port_str.is_empty()
        && port_str.chars().all(|c| c.is_ascii_digit())
        && port_str.parse::<u16>().is_ok_and(|p| p > 0)
}

/// 判断输入字符串是否表示 URL / 本地服务端口地址；若命中则返回规范化后的完整 URL。
pub(crate) fn parse_launcher_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("about:")
    {
        return Some(trimmed.to_string());
    }
    // `:3000` 或 `:5173/app` 形式补全为本地 HTTP 地址。
    if let Some(rest) = trimmed.strip_prefix(':') {
        let port_head = rest.split(['/', '?', '#']).next().unwrap_or("");
        if valid_port(port_head) {
            return Some(format!("http://localhost{trimmed}"));
        }
        return None;
    }
    let host_port = trimmed.split(['/', '?', '#']).next().unwrap_or("");
    if host_port == "localhost" || host_port.starts_with("localhost:") {
        if let Some((_, port)) = host_port.split_once(':')
            && !valid_port(port)
        {
            return None;
        }
        return Some(format!("http://{trimmed}"));
    }
    if let Some((host, port)) = host_port.split_once(':') {
        if !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'))
            && valid_port(port)
        {
            return Some(format!("http://{trimmed}"));
        }
        return None;
    }
    if trimmed.starts_with('.') || trimmed.starts_with('/') || trimmed.contains('\\') {
        return None;
    }
    let labels: Vec<&str> = host_port.split('.').collect();
    if labels.len() >= 2 && labels.iter().all(|l| !l.is_empty()) {
        let tld = labels.last().copied().unwrap_or("");
        let tld_lower = tld.to_ascii_lowercase();
        if tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic())
            && !NON_URL_EXTS.contains(&tld_lower.as_str())
        {
            return Some(format!("https://{trimmed}"));
        }
    }
    None
}

/// 将绝对工作区路径裁剪为简洁相对路径供搜索结果展示。
pub(crate) fn display_relative_path(full_path: &str, workspace_root: &str) -> String {
    if workspace_root.is_empty() {
        return full_path.to_string();
    }
    let root = workspace_root.trim_end_matches(['/', '\\']);
    full_path
        .strip_prefix(root)
        .map(|rest| rest.trim_start_matches(['/', '\\']).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| full_path.to_string())
}

/// 根据当前查询词构造统一排序的搜索命中列表（URL 直达 + 面板 + 工作区文件）。
pub(crate) fn build_launcher_hits(
    query: &str,
    entries: &[DirEntry],
    workspace_root: &str,
    cx: &App,
) -> Vec<LauncherHit> {
    let mut hits = Vec::new();
    if let Some(url) = parse_launcher_url(query) {
        hits.push(LauncherHit::Url { url });
    }

    let tool_candidates = launcher_entries().iter().enumerate().map(|(idx, entry)| {
        let title = tr(entry.label_key, cx);
        let desc = tr(entry.desc_key, cx);
        (idx, entry, title, desc)
    });
    let matched_tools = fuzzy_rank(query, tool_candidates, 8, |q, (_, entry, title, desc)| {
        let en_title = t_static(entry.label_key, Locale::En);
        let en_desc = t_static(entry.desc_key, Locale::En);
        best_fuzzy_score(
            q,
            [
                title.as_str(),
                desc.as_str(),
                en_title.as_str(),
                en_desc.as_str(),
                entry.id,
            ]
            .into_iter()
            .chain(entry.keywords.iter().copied()),
        )
    });
    for (idx, _, title, desc) in matched_tools {
        hits.push(LauncherHit::Tool {
            entry_idx: idx,
            title,
            desc,
        });
    }

    let file_candidates = entries.iter().filter(|e| e.kind != "dir").map(|e| {
        let rel = display_relative_path(&e.path, workspace_root);
        (e.name.clone(), rel, e.path.clone())
    });
    let matched_files = fuzzy_rank(query, file_candidates, 12, |q, (name, rel, _)| {
        best_fuzzy_score(q, [name.as_str(), rel.as_str()])
    });
    for (name, rel_path, full_path) in matched_files {
        hits.push(LauncherHit::File {
            name,
            rel_path,
            full_path,
        });
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::{display_relative_path, parse_launcher_url};

    #[test]
    fn parse_launcher_url_recognizes_web_targets_and_skips_source_files() {
        assert_eq!(
            parse_launcher_url("https://example.com/docs").as_deref(),
            Some("https://example.com/docs")
        );
        assert_eq!(
            parse_launcher_url("localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            parse_launcher_url(":5173/app").as_deref(),
            Some("http://localhost:5173/app")
        );
        assert_eq!(
            parse_launcher_url("127.0.0.1:8080").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            parse_launcher_url("gpui-kit.com").as_deref(),
            Some("https://gpui-kit.com")
        );

        assert!(parse_launcher_url("dock_launcher.rs").is_none());
        assert!(parse_launcher_url("Cargo.toml").is_none());
        assert!(parse_launcher_url("src/main.rs").is_none());
        assert!(parse_launcher_url("./package.json").is_none());
        assert!(parse_launcher_url("hello world").is_none());
    }

    #[test]
    fn display_relative_path_strips_workspace_root_cleanly() {
        assert_eq!(
            display_relative_path("/ws/repo/crates/ui/dock.rs", "/ws/repo"),
            "crates/ui/dock.rs"
        );
        assert_eq!(
            display_relative_path("/ws/repo/README.md", "/ws/repo/"),
            "README.md"
        );
    }
}
