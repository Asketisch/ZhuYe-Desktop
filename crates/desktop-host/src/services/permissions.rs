//! 权限规则查询与追加服务 —— 与核心 `zhuye_permissions` 三层 store 共用真值源。

use serde::{Deserialize, Serialize};
use zhuye_permissions::{
    FilePermissionStore, InMemoryPermissionStore, PermissionAction, PermissionRule, PermissionStore,
};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

/// 规则来源作用域。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleScope {
    /// `config.toml` 的 `[permissions]` 段（会话级，优先级最高）。
    Config,
    /// `<workspace>/.zhuye/permissions.toml`（项目级）。
    Project,
    /// `~/.zhuye/permissions.toml`（用户级，可写）。
    User,
}

/// 一条生效的权限规则（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRuleInfo {
    /// 工具名（精确匹配）。
    pub tool: String,
    /// `allow` / `deny` / `ask`。
    pub action: String,
    /// 工具名 glob（设置后忽略 `tool` 的精确匹配语义）。
    pub tool_glob: Option<String>,
    /// Bash 命令 glob（仅 Bash 工具 + 有命令上下文时生效）。
    pub shell_pattern: Option<String>,
    /// 资源 glob（如 `/etc/*` 或 URL 模式）。
    #[serde(default)]
    pub resource_glob: Option<String>,
    /// 规则来源作用域。
    pub scope: RuleScope,
}

/// 要追加的权限规则（camelCase 出线）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRuleInput {
    /// 工具名（精确匹配），如 `"Bash"`。
    pub tool: String,
    /// `allow` / `deny` / `ask`。
    pub action: String,
    /// 工具名 glob（设置后忽略 `tool` 的精确匹配语义）。
    #[serde(default)]
    pub tool_glob: Option<String>,
    /// Bash 命令 glob（仅 Bash 工具 + 有命令上下文时生效）。
    #[serde(default)]
    pub shell_pattern: Option<String>,
    /// 资源 glob（如 `/etc/*` / `https://evil.example/*`）。
    #[serde(default)]
    pub resource_glob: Option<String>,
}

/// 缺失文件由核心视为空规则；解析或读取失败必须向调用方报告。
async fn list_rules(store: &dyn PermissionStore, scope: &str) -> HostResult<Vec<PermissionRule>> {
    store.list().await.map_err(|error| HostError {
        msg: format!("read {scope} permission rules: {error}"),
    })
}

/// 列出当前生效的权限规则（按作用域优先级排列：config -> project -> user）。
pub async fn list_permission_rules(agent: &MinimalAgent) -> HostResult<Vec<PermissionRuleInfo>> {
    let cfg_snapshot = agent.inner.cfg.read().clone();

    let mut out: Vec<PermissionRuleInfo> = Vec::new();
    if let Some(sec) = &cfg_snapshot.permissions {
        let cfg_store = InMemoryPermissionStore::new();
        for rule in sec.expanded_rules() {
            cfg_store.add(rule).await.map_err(|error| HostError {
                msg: format!("load config permission rules: {error}"),
            })?;
        }
        for r in list_rules(&cfg_store, "config").await? {
            out.push(PermissionRuleInfo {
                tool: r.tool,
                action: action_str(r.action),
                tool_glob: r.tool_glob,
                shell_pattern: r.shell_pattern,
                resource_glob: r.resource_glob,
                scope: RuleScope::Config,
            });
        }
    }

    let project_path =
        zhuye_config::paths::project_data_path(&agent.workspace(), &["permissions.toml"]);
    let project_store = FilePermissionStore::with_path(project_path);
    for r in list_rules(&project_store, "project").await? {
        out.push(PermissionRuleInfo {
            tool: r.tool,
            action: action_str(r.action),
            tool_glob: r.tool_glob,
            shell_pattern: r.shell_pattern,
            resource_glob: r.resource_glob,
            scope: RuleScope::Project,
        });
    }

    let user_store = FilePermissionStore::with_default_home().map_err(|error| HostError {
        msg: format!("locate user permission store: {error}"),
    })?;
    for r in list_rules(&user_store, "user").await? {
        out.push(PermissionRuleInfo {
            tool: r.tool,
            action: action_str(r.action),
            tool_glob: r.tool_glob,
            shell_pattern: r.shell_pattern,
            resource_glob: r.resource_glob,
            scope: RuleScope::User,
        });
    }

    Ok(out)
}

/// `PermissionAction` → 线格式字符串。
fn action_str(a: PermissionAction) -> String {
    match a {
        PermissionAction::Allow => "allow".into(),
        PermissionAction::Deny => "deny".into(),
        PermissionAction::Ask => "ask".into(),
    }
}

/// 写前确认已存在文件非只读，防止原子 rename 绕过文件只读保护。
pub fn guard_readonly_target(path: &std::path::Path) -> HostResult<()> {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(HostError {
                msg: format!("stat user permission file: {error}"),
            });
        }
    };
    if metadata.permissions().readonly() {
        return Err(HostError {
            msg: "user permission file is read-only".into(),
        });
    }
    Ok(())
}

/// 追加一条用户级权限规则（`~/.zhuye/permissions.toml`）。
pub async fn add_permission_rule(rule: PermissionRuleInput) -> HostResult<()> {
    let rule = build_permission_rule(rule)?;
    let store = FilePermissionStore::with_default_home().map_err(|e| HostError {
        msg: format!("locate user permission store: {e}"),
    })?;
    guard_readonly_target(store.path())?;
    store.add(rule).await.map_err(|e| HostError {
        msg: format!("add permission rule: {e}"),
    })
}

/// 校验 + 构造核心规则（纯函数，便于单测）。
pub fn build_permission_rule(input: PermissionRuleInput) -> HostResult<PermissionRule> {
    let action = match input.action.as_str() {
        "allow" => PermissionAction::Allow,
        "deny" => PermissionAction::Deny,
        "ask" => PermissionAction::Ask,
        other => {
            return Err(HostError {
                msg: format!("unknown permission action '{other}' (allow|deny|ask)"),
            });
        }
    };
    let tool = input.tool.trim();
    if tool.is_empty() {
        return Err(HostError {
            msg: "permission rule needs a non-empty tool name".into(),
        });
    }
    Ok(PermissionRule {
        tool: tool.to_string(),
        action,
        tool_glob: input.tool_glob,
        shell_pattern: input.shell_pattern,
        resource_glob: input.resource_glob,
    })
}

/// 审批白名单前缀列表（持久化于 `~/.zhuye/approval_allowlist.json`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Allowlist {
    pub prefixes: Vec<String>,
}

fn allowlist_path() -> Option<std::path::PathBuf> {
    zhuye_config::paths::data_path(&["approval_allowlist.json"])
}

/// 读取前缀白名单（文件缺失视为空表，解析失败报错以防误覆盖）。
pub fn load_allowlist() -> HostResult<Allowlist> {
    let Some(path) = allowlist_path() else {
        return Ok(Allowlist::default());
    };
    match std::fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| HostError {
            msg: format!(
                "allowlist 文件解析失败: {} ({e})；修好该文件前不会覆盖它",
                path.display()
            ),
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Allowlist::default()),
        Err(err) => Err(HostError::from(err)),
    }
}

/// 去重裁剪并原子保存前缀白名单（最多保留 1024 条）。
pub fn save_allowlist(list: Allowlist) -> HostResult<()> {
    let mut set = std::collections::BTreeSet::new();
    for p in list.prefixes {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            set.insert(trimmed.to_string());
        }
    }
    let mut deduped: Vec<String> = set.into_iter().collect();
    if deduped.len() > 1024 {
        deduped.truncate(1024);
    }
    let path = allowlist_path().ok_or_else(|| HostError {
        msg: "no HOME for allowlist".into(),
    })?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json =
        serde_json::to_string_pretty(&Allowlist { prefixes: deduped }).map_err(|e| HostError {
            msg: format!("serialize allowlist: {e}"),
        })?;
    crate::persistence::write_atomic(&path, json.as_bytes())?;
    Ok(())
}

/// 检查目标命令是否命中任一已保存的前缀。
pub fn check_allowlist(prefix: &str) -> HostResult<bool> {
    let target = prefix.trim();
    if target.is_empty() {
        return Ok(false);
    }
    let list = load_allowlist()?;
    Ok(list.prefixes.iter().any(|p| target.starts_with(p.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(tool: &str, action: &str) -> PermissionRuleInput {
        PermissionRuleInput {
            tool: tool.to_string(),
            action: action.to_string(),
            tool_glob: None,
            shell_pattern: None,
            resource_glob: None,
        }
    }

    #[test]
    fn builds_allow_rule() {
        let rule = build_permission_rule(input("Bash", "allow")).expect("valid");
        assert_eq!(rule.tool, "Bash");
        assert!(matches!(rule.action, PermissionAction::Allow));
    }

    #[test]
    fn trims_tool_name() {
        let rule = build_permission_rule(input("  Read  ", "allow")).expect("valid");
        assert_eq!(rule.tool, "Read");
    }

    #[test]
    fn rejects_unknown_action() {
        let err = build_permission_rule(input("Bash", "maybe")).expect_err("invalid action");
        assert!(err.msg.contains("unknown permission action"));
    }

    #[test]
    fn rejects_empty_tool() {
        let err = build_permission_rule(input("   ", "allow")).expect_err("empty tool");
        assert!(err.msg.contains("non-empty tool"));
    }

    #[cfg(unix)]
    #[test]
    fn guard_rejects_read_only_file_but_passes_absent_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("permissions.toml");
        std::fs::write(&path, "[[rule]]\ntool = \"x\"\naction = \"deny\"\n").unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        let err = guard_readonly_target(&path).expect_err("read-only target");
        assert!(err.msg.contains("read-only"));
        assert!(guard_readonly_target(&dir.path().join("absent.toml")).is_ok());
    }

    #[test]
    fn escaped_literal_shell_pattern_matches_only_the_original_command() {
        use zhuye_permissions::{RuleMatch, evaluate_with_context};
        let mut request = input("Bash", "allow");
        request.shell_pattern = Some("echo [*] [?] [[]x[]] [{]a,b[}]".into());
        let rules = [build_permission_rule(request).unwrap()];
        assert_eq!(
            evaluate_with_context(&rules, "Bash", Some("echo * ? [x] {a,b}")),
            RuleMatch::Ask
        );
        assert_eq!(
            evaluate_with_context(&rules, "Bash", Some("echo anything x [x] {a,b}")),
            RuleMatch::NoMatch
        );
        let mut plain = input("Bash", "allow");
        plain.shell_pattern = Some("echo status".into());
        let plain_rules = [build_permission_rule(plain).unwrap()];
        assert_eq!(
            evaluate_with_context(&plain_rules, "Bash", Some("echo status")),
            RuleMatch::Allow
        );
    }

    #[test]
    fn preserves_resource_glob_in_built_rule() {
        let mut req = input("WebFetch", "deny");
        req.resource_glob = Some("https://secret.internal/*".into());
        let rule = build_permission_rule(req).unwrap();
        assert_eq!(
            rule.resource_glob.as_deref(),
            Some("https://secret.internal/*")
        );
    }
}
