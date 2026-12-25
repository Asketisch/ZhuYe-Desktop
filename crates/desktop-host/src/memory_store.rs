//! Memory 存储 —— 将 memory entry 持久化到 `MEMORY.md` 文件。
//!
//! 支持两个 scope:
//! - `project` —— 存储在当前工作区根目录 `.zhuye/agent-memory/<agent>/MEMORY.md`
//!   （由调用方传入活动工作区,与 shell/git/files 同源 —— 打包成 .app 后
//!   进程 cwd 不可写,也不再跟随不了 `zhuye_set_workspace`）;
//! - `user` —— 存储在 `$ZHUYE_HOME/agent-memory/<agent>/MEMORY.md`（未设 `ZHUYE_HOME` 时回落 `~/.zhuye`）。
//!
//! 每条 entry 以 `## <key>` 标题块形式保存；无法安全拆分的文件作为整份文档编辑。
//!
//! ## 路径口径
//!
//! 与运行时及后台整理任务共用 `zhuye_config::paths::data_path` 与上游
//! [`zhuye_memory::resolve_path_with_data_dir`] 单源口径。

use std::path::{Path, PathBuf};

use serde::Serialize;
use zhuye_memory::{MemoryScope, resolve_path_with_data_dir, split_sections};

/// 按 `$ZHUYE_HOME`（默认 `$HOME/.zhuye`）解析 `Project` / `User` 作用域的 `MEMORY.md` 路径。
pub(crate) fn resolve_memory_path(
    scope: MemoryScope,
    project_root: &Path,
    active_agent: &str,
) -> anyhow::Result<PathBuf> {
    let user_data_dir = match scope {
        MemoryScope::User => {
            zhuye_config::paths::data_path(&[]).ok_or_else(|| anyhow::anyhow!("no home dir"))?
        }
        MemoryScope::Project => PathBuf::new(),
        MemoryScope::Session => anyhow::bail!("session memory is not persisted"),
    };
    resolve_path_with_data_dir(scope, project_root, &user_data_dir, active_agent)
        .map_err(|e| anyhow::anyhow!("resolve memory path: {e}"))
}

/// 记忆条目 DTO。
#[derive(Debug, Clone, Serialize)]
pub struct MemoryEntry {
    pub scope: String, // "project" | "user"
    pub key: String,
    pub value: String,
    #[serde(rename = "wholeDocument", skip_serializing_if = "Option::is_none")]
    pub whole_document: Option<bool>,
}

#[derive(Default)]
pub struct MemoryStore;

impl MemoryStore {
    /// 对基于列表快照发起的修改校验原内容，避免覆盖较新的记忆。
    fn check_expected_value(
        scope: &str,
        key: &str,
        content: &str,
        whole_document: bool,
        expected: Option<&str>,
    ) -> anyhow::Result<()> {
        if let Some(expected) = expected {
            let matches = memory_entries(scope, content).into_iter().any(|entry| {
                entry.key == key
                    && entry.value == expected
                    && entry.whole_document.unwrap_or(false) == whole_document
            });
            if !matches {
                anyhow::bail!("memory entry changed or was removed; reload before retrying");
            }
        }
        Ok(())
    }

    /// 列出所有 scope 下的 memory 条目。
    pub fn list(
        &self,
        project_root: &Path,
        active_agent: &str,
    ) -> anyhow::Result<Vec<MemoryEntry>> {
        let mut entries = Vec::new();
        for (scope, path) in self.scopes(project_root, active_agent)? {
            let content = read_memory_file(&path)?;
            entries.extend(memory_entries(scope, &content));
        }
        Ok(entries)
    }

    /// 按核心解析器拆分各文件，保留原始标题及文件内序号。
    pub fn sections(
        &self,
        project_root: &Path,
        active_agent: &str,
    ) -> anyhow::Result<Vec<zhuye_memory::MemorySection>> {
        let mut sections = Vec::new();
        for (scope, path) in self.scopes(project_root, active_agent)? {
            let content = read_memory_file(&path)?;
            if !content.trim().is_empty() {
                sections.extend(split_sections(memory_scope(scope), &content));
            }
        }
        Ok(sections)
    }

    /// 新增 memory entry。
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &self,
        scope: &str,
        key: &str,
        value: &str,
        project_root: &Path,
        active_agent: &str,
        replace_document: bool,
        create_only: bool,
        expected_value: Option<&str>,
    ) -> anyhow::Result<()> {
        validate_key(key)?;
        if replace_document && create_only {
            anyhow::bail!("cannot create a whole-document replacement");
        }
        let path = self.path(scope, project_root, active_agent)?;
        reject_memory_write_links(scope, project_root, &path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        reject_memory_write_links(scope, project_root, &path)?;
        let mut current = read_memory_file(&path)?;
        Self::check_expected_value(scope, key, &current, replace_document, expected_value)?;
        if replace_document {
            ensure_whole_document(scope, key, &current)?;
            crate::persistence::write_atomic_bytes(
                &path,
                value.as_bytes(),
                crate::persistence::SymlinkPolicy::RejectLink,
            )?;
            return Ok(());
        }
        if value.lines().any(|line| line.starts_with("## ")) {
            anyhow::bail!("memory value cannot contain a level-two heading");
        }
        if create_only
            && memory_entries(scope, &current)
                .iter()
                .any(|entry| entry.key == key)
        {
            anyhow::bail!("memory entry already exists: {key}");
        }
        let heading = format!("## {key}");
        let matching = split_sections(memory_scope(scope), &current)
            .iter()
            .filter(|section| section.title == key)
            .count();
        if matching > 0 && create_only {
            anyhow::bail!("memory entry already exists: {key}");
        }
        if matching > 1 || (matching == 1 && find_exact_heading_line(&current, &heading).is_none())
        {
            anyhow::bail!("memory entry has ambiguous headings: {key}");
        }
        if let Some((_start, line_end)) = find_exact_heading_line(&current, &heading) {
            let end = current[line_end..]
                .find("\n## ")
                .map_or(current.len(), |i| line_end + i);
            if find_exact_heading_line(&current[end..], &heading).is_some() {
                anyhow::bail!("memory entry has duplicate headings: {key}");
            }
            let updated = format!("{}\n{}{}", &current[..line_end], value, &current[end..]);
            crate::persistence::write_atomic_bytes(
                &path,
                updated.as_bytes(),
                crate::persistence::SymlinkPolicy::RejectLink,
            )?;
            return Ok(());
        }
        if !current.is_empty() && !current.ends_with('\n') {
            current.push('\n');
        }
        current.push_str(&format!("\n## {key}\n{value}\n"));
        crate::persistence::write_atomic_bytes(
            &path,
            current.as_bytes(),
            crate::persistence::SymlinkPolicy::RejectLink,
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn remove(
        &self,
        scope: &str,
        key: &str,
        project_root: &Path,
        active_agent: &str,
        replace_document: bool,
        expected_value: Option<&str>,
    ) -> anyhow::Result<()> {
        validate_key(key)?;
        let path = self.path(scope, project_root, active_agent)?;
        reject_memory_write_links(scope, project_root, &path)?;
        let current = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && expected_value.is_none() =>
            {
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        Self::check_expected_value(scope, key, &current, replace_document, expected_value)?;
        if replace_document {
            ensure_whole_document(scope, key, &current)?;
            std::fs::remove_file(path)?;
            return Ok(());
        }
        // 整行精确匹配 `## <key>`:子串前缀匹配会让 key "a" 命中
        // "## about" 的块起点,误删别的条目。
        let heading = format!("## {key}");
        let matching = split_sections(memory_scope(scope), &current)
            .iter()
            .filter(|section| section.title == key)
            .count();
        if matching > 1 || (matching == 1 && find_exact_heading_line(&current, &heading).is_none())
        {
            anyhow::bail!("memory entry has ambiguous headings: {key}");
        }
        if let Some((start, line_end)) = find_exact_heading_line(&current, &heading) {
            let end = current[line_end..]
                .find("\n## ")
                .map_or(current.len(), |index| line_end + index);
            if find_exact_heading_line(&current[end..], &heading).is_some() {
                anyhow::bail!("memory entry has duplicate headings: {key}");
            }
            let mut updated = String::with_capacity(current.len());
            updated.push_str(&current[..start]);
            updated.push_str(&current[end..]);
            crate::persistence::write_atomic_bytes(
                &path,
                updated.as_bytes(),
                crate::persistence::SymlinkPolicy::RejectLink,
            )?;
        }
        Ok(())
    }

    fn scopes(
        &self,
        project_root: &Path,
        active_agent: &str,
    ) -> anyhow::Result<[(&'static str, PathBuf); 2]> {
        Ok([
            ("project", self.path("project", project_root, active_agent)?),
            ("user", self.path("user", project_root, active_agent)?),
        ])
    }

    /// 解析某 scope 的 `MEMORY.md` 路径。
    ///
    /// 经核心的 `resolve_path` —— 与运行时 pre_loop 注入记忆的路径口径
    /// 逐字一致(同一 `<agent>` 段来源)。
    fn path(
        &self,
        scope: &str,
        project_root: &Path,
        active_agent: &str,
    ) -> anyhow::Result<PathBuf> {
        let scope = match scope {
            "project" => MemoryScope::Project,
            "user" => MemoryScope::User,
            other => anyhow::bail!("unknown memory scope: {other}"),
        };
        resolve_memory_path(scope, project_root, active_agent)
    }
}

fn reject_memory_write_links(scope: &str, project_root: &Path, path: &Path) -> anyhow::Result<()> {
    crate::persistence::reject_links(path)?;
    // 修复原因/依据：工作区记忆写入额外逐级校验 project_root 之下的目录链，防止经祖先软链逃逸写往工作区外。
    if scope == "project"
        && let Ok(rel) = path.strip_prefix(project_root)
    {
        let mut cur = project_root.to_path_buf();
        for comp in rel.components() {
            cur.push(comp);
            match std::fs::symlink_metadata(&cur) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    anyhow::bail!("记忆路径包含符号链接，拒绝写入: {}", cur.display());
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
                Err(err) => return Err(err.into()),
            }
        }
    }
    Ok(())
}

fn read_memory_file(path: &Path) -> anyhow::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

fn validate_key(key: &str) -> anyhow::Result<()> {
    if key.is_empty() || key.trim() != key || key.contains('\n') || key.contains('\r') {
        anyhow::bail!("memory key must be a nonempty single line without surrounding whitespace");
    }
    Ok(())
}

fn memory_entries(scope: &str, content: &str) -> Vec<MemoryEntry> {
    if content.trim().is_empty() {
        return Vec::new();
    }
    let sections: Vec<_> = split_sections(memory_scope(scope), content)
        .into_iter()
        .filter(|section| !section.title.is_empty() || !section.body.trim().is_empty())
        .collect();
    let mut keys = std::collections::HashSet::new();
    let malformed_heading = content
        .lines()
        .filter_map(|line| line.strip_prefix("## "))
        .any(|title| title.is_empty() || title.trim() != title);
    if malformed_heading
        || sections
            .iter()
            .any(|section| section.title.is_empty() || !keys.insert(section.title.clone()))
    {
        return vec![MemoryEntry {
            scope: scope.to_string(),
            key: "(all)".into(),
            value: content.to_string(),
            whole_document: Some(true),
        }];
    }
    sections
        .into_iter()
        .map(|section| {
            let heading = format!("## {}", section.title);
            let (_, line_end) =
                find_exact_heading_line(content, &heading).expect("validated heading");
            let end = content[line_end..]
                .find("\n## ")
                .map_or(content.len(), |i| line_end + i);
            let body = if end > line_end {
                &content[line_end + 1..end]
            } else {
                ""
            };
            MemoryEntry {
                scope: scope.to_string(),
                key: section.title,
                value: body.to_string(),
                whole_document: None,
            }
        })
        .collect()
}

fn memory_scope(scope: &str) -> MemoryScope {
    if scope == "project" {
        MemoryScope::Project
    } else {
        MemoryScope::User
    }
}

fn ensure_whole_document(scope: &str, key: &str, content: &str) -> anyhow::Result<()> {
    let entries = memory_entries(scope, content);
    if key != "(all)" || entries.len() != 1 || entries[0].whole_document != Some(true) {
        anyhow::bail!("memory document changed; reload before replacing it");
    }
    Ok(())
}

/// 在文本中查找整行恰为 `heading` 的行,返回 (行起始字节, 行尾字节,不含换行)。
fn find_exact_heading_line(text: &str, heading: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(rel) = text[from..].find(heading) {
        let start = from + rel;
        let at_line_start = start == 0 || text.as_bytes()[start - 1] == b'\n';
        let line_end = text[start..].find('\n').map_or(text.len(), |i| start + i);
        if at_line_start && text[start..line_end].trim_end() == heading {
            return Some((start, line_end));
        }
        from = start + heading.len();
    }
    None
}

#[cfg(test)]
mod tests;
