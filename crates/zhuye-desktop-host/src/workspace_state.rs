//! 工作区状态管理 —— 维护全局工作区路径覆盖。
//!
//! 通过 `once_cell::Lazy` 单例 + `RwLock` 提供跨线程安全的
//! workspace override 读写。优先级高于启动时捕获的 cwd。
//!
//! v1.11 桌面#5:多目录综合工作区 —— `ADDITIONAL_DIRS` 承载主工作区
//! **之外**的附加目录(合成一个项目视图)。引擎侧语义:附加目录拼进
//! `AgentConfig.sandbox_writable`(`[sandbox].writable_dirs` 同源),
//! 文件类工具的沙箱边界与相对解析对其放行;主工作区仍是规范根
//! (memory / skills / rollout 相对它),协议层不动(v0 冻结)。

use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use parking_lot::RwLock;

#[derive(Clone, Default)]
enum WorkspaceSelection {
    #[default]
    Default,
    Assigned(PathBuf),
    Unassigned,
}

static WORKSPACE_SELECTION: Lazy<RwLock<WorkspaceSelection>> =
    Lazy::new(|| RwLock::new(WorkspaceSelection::Default));

/// v1.11 桌面#5:主工作区之外的附加目录(跨线程共享,bind 时拼进
/// sandbox_writable)。
static ADDITIONAL_DIRS: Lazy<RwLock<Vec<PathBuf>>> = Lazy::new(|| RwLock::new(Vec::new()));

/// `workspaces.json` 一条记录里恢复所需的字段(与 commands::workspaces
/// 的 `WorkspaceInfo` 同构,这里只取必要子集避免模块间类型纠缠)。
#[derive(serde::Deserialize)]
struct WorkspaceCandidate {
    path: String,
    #[serde(default)]
    last_used: u64,
    #[serde(default)]
    hidden: bool,
}

/// 从 workspaces.json 原文挑选「最近使用的非隐藏、仍存在的目录」。
/// 纯函数 —— 可测,不触 IO 与全局态。
fn pick_last_used(raw: &str) -> Option<PathBuf> {
    let list: Vec<WorkspaceCandidate> = serde_json::from_str(raw).ok()?;
    list.into_iter()
        .filter(|c| !c.hidden)
        .filter(|c| PathBuf::from(&c.path).is_dir())
        .max_by_key(|c| c.last_used)
        .map(|c| PathBuf::from(c.path))
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

pub struct WorkspaceState;

impl WorkspaceState {
    pub fn set(path: PathBuf) {
        *WORKSPACE_SELECTION.write() = WorkspaceSelection::Assigned(path);
    }

    /// 切换为「无归属工作区」草稿/会话态（仅保留安全默认运行目录，不归属于任何项目）。
    pub fn set_unassigned() {
        *WORKSPACE_SELECTION.write() = WorkspaceSelection::Unassigned;
        ADDITIONAL_DIRS.write().clear();
    }

    /// 当前是否处于显式「不属于任何工作区」状态。
    pub fn is_unassigned() -> bool {
        matches!(*WORKSPACE_SELECTION.read(), WorkspaceSelection::Unassigned)
    }

    /// 无工作区会话的底层运行时目录（优先隔离 `$ZHUYE_HOME`，否则 `$HOME` / 系统临时目录）。
    fn unassigned_runtime_dir() -> PathBuf {
        std::env::var_os("ZHUYE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| dirs::home_dir().filter(|p| p.is_dir()))
            .unwrap_or_else(std::env::temp_dir)
    }

    /// 启动恢复:取 `workspaces.json` 里最近使用的**非隐藏**工作区作为
    /// 本次启动的默认工作区。
    ///
    /// 背景:Finder / Dock 启动的桌面 app 进程 cwd 是 `/`,而 MinimalAgent
    /// 的 workspace fallback 是进程 cwd —— 首页新会话会归属无意义的根
    /// 目录,再叠加「用户此前移除(隐藏)了 `/` 项目」就表现为新会话在
    /// 侧栏彻底消失(分组函数按 hidden 过滤,有意的语义)。恢复「上次
    /// 项目」才符合桌面使用预期。无历史 / 全部隐藏 / 路径已不存在时
    /// 切回显式无工作区态,避免把 `/` 或 `$HOME` 误记成普通工作区。
    pub fn restore_last_used() {
        let Some(file) = zhuye_config::paths::data_path(&["workspaces.json"]) else {
            return;
        };
        let raw = match std::fs::read_to_string(&file) {
            Ok(raw) => raw,
            Err(_) => {
                if std::env::current_dir()
                    .ok()
                    .is_some_and(|cwd| cwd == Path::new("/"))
                {
                    WorkspaceState::set_unassigned();
                }
                return;
            }
        };
        match pick_last_used(&raw) {
            Some(path) => WorkspaceState::set(path),
            None => WorkspaceState::set_unassigned(),
        }
    }

    pub fn get() -> Option<PathBuf> {
        match &*WORKSPACE_SELECTION.read() {
            WorkspaceSelection::Default => None,
            WorkspaceSelection::Assigned(path) => Some(path.clone()),
            WorkspaceSelection::Unassigned => Some(Self::unassigned_runtime_dir()),
        }
    }

    /// v1.11 桌面#5:替换附加目录集(全量覆盖;切换主工作区时清空)。
    pub fn set_additional_dirs(dirs: Vec<PathBuf>) {
        *ADDITIONAL_DIRS.write() = dirs;
    }

    /// v1.11 桌面#5:读当前附加目录快照(thread_factory bind 时拼
    /// sandbox_writable)。
    pub fn additional_dirs() -> Vec<PathBuf> {
        ADDITIONAL_DIRS.read().clone()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    static STATE_TEST_LOCK: Lazy<tokio::sync::Mutex<()>> =
        Lazy::new(|| tokio::sync::Mutex::new(()));

    pub(crate) async fn lock_workspace_for_test_async() -> tokio::sync::MutexGuard<'static, ()> {
        STATE_TEST_LOCK.lock().await
    }

    pub(crate) fn lock_workspace_for_test_blocking() -> tokio::sync::MutexGuard<'static, ()> {
        STATE_TEST_LOCK.blocking_lock()
    }

    #[test]
    fn set_and_get_share_the_same_override() {
        let _guard = STATE_TEST_LOCK.blocking_lock();
        let path = PathBuf::from("/tmp/zhuye-workspace-state-test");
        WorkspaceState::set(path.clone());
        assert!(!WorkspaceState::is_unassigned());
        assert_eq!(WorkspaceState::get(), Some(path));
    }

    #[test]
    fn set_unassigned_clears_additional_dirs_and_marks_unassigned() {
        let _guard = STATE_TEST_LOCK.blocking_lock();
        let path = PathBuf::from("/tmp/zhuye-workspace-assigned-before-clear");
        WorkspaceState::set(path);
        WorkspaceState::set_additional_dirs(vec![PathBuf::from("/tmp/extra-dir")]);
        WorkspaceState::set_unassigned();
        assert!(WorkspaceState::is_unassigned());
        assert!(WorkspaceState::additional_dirs().is_empty());
        assert!(WorkspaceState::get().is_some_and(|p| p.is_dir()));
        // 恢复默认测试路径，避免影响同进程其它用例。
        WorkspaceState::set(PathBuf::from("/tmp/zhuye-workspace-state-test"));
    }

    #[test]
    fn additional_dirs_roundtrip_and_reset() {
        let _guard = STATE_TEST_LOCK.blocking_lock();
        WorkspaceState::set_additional_dirs(vec![
            PathBuf::from("/tmp/extra-a"),
            PathBuf::from("/tmp/extra-b"),
        ]);
        assert_eq!(
            WorkspaceState::additional_dirs(),
            vec![PathBuf::from("/tmp/extra-a"), PathBuf::from("/tmp/extra-b")]
        );
        // 全量覆盖。
        WorkspaceState::set_additional_dirs(vec![PathBuf::from("/tmp/extra-c")]);
        assert_eq!(
            WorkspaceState::additional_dirs(),
            vec![PathBuf::from("/tmp/extra-c")]
        );
        // 清空(切换主工作区时)。
        WorkspaceState::set_additional_dirs(Vec::new());
        assert!(WorkspaceState::additional_dirs().is_empty());
        // 恢复主工作区状态,不影响其他用例。
        WorkspaceState::set(PathBuf::from("/tmp/zhuye-workspace-state-test"));
    }

    #[test]
    fn pick_last_used_prefers_recent_non_hidden_existing() {
        // 真实临时目录 / 已隐藏高分记录 / 不存在目录 —— 三个过滤维度各占一条。
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("existing");
        std::fs::create_dir_all(&existing).unwrap();
        let missing = dir.path().join("zhuye-restore-missing-dir");
        let raw = serde_json::json!([
            { "path": existing, "label": "tmp", "last_used": 10, "session_count": 0, "hidden": false },
            { "path": existing, "label": "tmp-old", "last_used": 99, "session_count": 0, "hidden": true },
            { "path": missing, "label": "ghost", "last_used": 50, "session_count": 0, "hidden": false }
        ])
        .to_string();
        assert_eq!(pick_last_used(&raw), Some(existing));
    }

    #[test]
    fn pick_last_used_all_hidden_or_broken_yields_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(pick_last_used("[]"), None);
        assert_eq!(pick_last_used("not json"), None);
        let raw = serde_json::json!([
            { "path": dir.path(), "label": "h", "last_used": 1, "session_count": 0, "hidden": true }
        ])
        .to_string();
        assert_eq!(pick_last_used(&raw), None);
    }

    #[test]
    fn pick_last_used_missing_fields_default_to_zero_visible() {
        // serde default:无 last_used / 无 hidden 的记录 = 可选的零分候选。
        let dir = tempfile::tempdir().unwrap();
        let raw = serde_json::json!([
            { "path": dir.path(), "label": "bare" }
        ])
        .to_string();
        assert_eq!(pick_last_used(&raw), Some(dir.path().to_path_buf()));
    }
}
