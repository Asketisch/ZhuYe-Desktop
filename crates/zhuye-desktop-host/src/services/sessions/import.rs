//! 外部 Agent 会话发现、摘要预览与批量导入宿主服务。

use std::path::PathBuf;

use zhuye_rollout::path::default_base;

use crate::domain::session_import::{
    DiscoveredImportSession, ImportBatchReport, ImportOptions, ImportSourceKind,
    discover_sessions_with_home, import_paths, inspect_paths,
};
use crate::error::HostResult;

/// 扫描本机默认目录下全部或指定来源的外部历史会话（只读预览，不写磁盘）。
pub async fn discover_importable_sessions(
    kind: ImportSourceKind,
) -> HostResult<Vec<DiscoveredImportSession>> {
    discover_importable_sessions_scoped(None, None, kind).await
}

/// 在显式或默认的 Rollout 根目录与用户主目录下扫描可导入会话（支持测试隔离）。
pub async fn discover_importable_sessions_scoped(
    base_override: Option<PathBuf>,
    home_override: Option<PathBuf>,
    kind: ImportSourceKind,
) -> HostResult<Vec<DiscoveredImportSession>> {
    tokio::task::spawn_blocking(move || {
        let base = base_override.unwrap_or_else(default_base);
        let resolved_home =
            home_override.or_else(crate::domain::session_import::helpers::user_home_dir);
        discover_sessions_with_home(&base, resolved_home.as_deref(), kind)
    })
    .await
    .map_err(|e| crate::error::HostError::from(format!("扫描外部会话任务失败: {e}")))
}

/// 扫描用户通过原生文件对话框手动挑选的路径列表（文件或目录，自动嗅探格式）。
pub async fn inspect_import_paths(
    paths: Vec<PathBuf>,
    base_override: Option<PathBuf>,
) -> HostResult<Vec<DiscoveredImportSession>> {
    tokio::task::spawn_blocking(move || {
        let base = base_override.unwrap_or_else(default_base);
        inspect_paths(&base, &paths, ImportSourceKind::Auto)
    })
    .await
    .map_err(|e| crate::error::HostError::from(format!("解析手动挑选会话文件失败: {e}")))
}

/// 将选定会话文件批量转换写入本地 Rollout 存储（`$ZHUYE_HOME/sessions/`），并同步登记其所属工作区。
pub async fn import_sessions(
    agent: Option<&crate::state::MinimalAgent>,
    paths: Vec<PathBuf>,
    kind: ImportSourceKind,
    opts: ImportOptions,
    base_override: Option<PathBuf>,
) -> HostResult<ImportBatchReport> {
    let agent = agent.cloned();
    tokio::task::spawn_blocking(move || {
        let is_default_base = base_override.is_none();
        let base = base_override.unwrap_or_else(default_base);
        let report = import_paths(&base, &paths, kind, &opts);
        if is_default_base && !opts.dry_run && !report.imported.is_empty() {
            let workspaces: Vec<String> = report
                .imported
                .iter()
                .filter_map(|item| item.workspace.clone())
                .collect();
            let res = match agent.as_ref() {
                Some(agent) => {
                    crate::services::workspaces::register_imported_workspaces(agent, &workspaces)
                }
                None => {
                    crate::services::workspaces::register_imported_workspaces_default(&workspaces)
                }
            };
            if let Err(err) = res {
                tracing::warn!(error = %err.msg, "登记导入会话工作区历史失败");
            }
        }
        report
    })
    .await
    .map_err(|e| crate::error::HostError::from(format!("导入外部会话任务失败: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn service_discovers_inspects_and_imports_in_isolated_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let base = tmp.path().join("sessions");
        let proj = home.join(".claude").join("projects").join("demo");
        std::fs::create_dir_all(&proj).unwrap();

        let tid = "66666666-7777-4888-8999-aaaaaaaaaaaa";
        let file = proj.join(format!("{tid}.jsonl"));
        std::fs::write(
            &file,
            format!(
                r#"{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-18T10:00:00Z","cwd":"/demo","message":{{"role":"user","content":"服务层测试消息"}}}}
{{"type":"assistant","sessionId":"{tid}","timestamp":"2026-10-18T10:00:02Z","message":{{"role":"assistant","model":"anthropic/claude-sonnet-4-5","content":[{{"type":"text","text":"服务层响应"}}]}}}}"#
            ),
        )
        .unwrap();

        let found = discover_importable_sessions_scoped(
            Some(base.clone()),
            Some(home),
            ImportSourceKind::Auto,
        )
        .await
        .unwrap();
        assert_eq!(found.len(), 1);
        assert!(!found[0].already_exists);

        let inspected = inspect_import_paths(vec![file.clone()], Some(base.clone()))
            .await
            .unwrap();
        assert_eq!(inspected.len(), 1);
        assert_eq!(inspected[0].thread_id, tid);

        let report = import_sessions(
            None,
            vec![file],
            ImportSourceKind::Auto,
            ImportOptions::default(),
            Some(base.clone()),
        )
        .await
        .unwrap();
        assert_eq!(report.imported.len(), 1);
        assert_eq!(report.imported[0].thread_id, tid);
        assert_eq!(report.imported[0].workspace.as_deref(), Some("/demo"));
        assert!(crate::domain::session_import::session_exists_in_base(
            &base,
            zhuye_protocol::ThreadId::parse_str(tid).unwrap()
        ));
    }
}
