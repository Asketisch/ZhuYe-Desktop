//! 实例级宿主机工作区与桌面偏好协调模块。
//!
//! 取代原进程级全局单例 `WorkspaceState` 与 `AgentState`，将当前工作区选择态、
//! 多目录附加列表、`workspaces.json` 历史管理与 `desktop.json` 偏好收拢至每个
//! [`MinimalAgent`] 实例内部；生产环境消费 `$ZHUYE_HOME`/`$HOME/.zhuye`，隔离测试
//! 实例按各自独立 `TempDir` 完全隔离，彻底消除并发测试互斥锁与状态串扰。

mod desktop_prefs;
pub(crate) mod history;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use parking_lot::{Mutex, RwLock};

use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

#[cfg(test)]
pub(crate) use desktop_prefs::DEFAULT_ACTIVE_AGENT;
use history::WorkspaceInfo;
pub use history::{is_placeholder_workspace_path, normalize_remote_path, same_path};

#[derive(Clone, Default)]
enum WorkspaceSelection {
    #[default]
    Default,
    Assigned(PathBuf),
    Unassigned,
}

enum WorkspaceDataDir {
    /// 遵循进程 `$ZHUYE_HOME` > `$HOME/.zhuye` 单源路径（生产环境）。
    Global,
    /// 测试实例独占临时目录（隔离 `workspaces.json` 与 `desktop.json`）。
    Isolated(tempfile::TempDir),
}

impl WorkspaceDataDir {
    fn resolve(&self, file_name: &str) -> Option<PathBuf> {
        match self {
            Self::Global => zhuye_config::paths::data_path(&[file_name]),
            Self::Isolated(dir) => Some(dir.path().join(file_name)),
        }
    }
}

/// 挂在 `MinimalAgentInner` 内的实例级工作区与桌面偏好状态。
pub(crate) struct HostWorkspace {
    fallback_workspace: PathBuf,
    data_dir: WorkspaceDataDir,
    selection: RwLock<WorkspaceSelection>,
    additional_dirs: RwLock<Vec<PathBuf>>,
    history_lock: Mutex<()>,
    desktop_prefs: desktop_prefs::DesktopPrefsStore,
}

impl HostWorkspace {
    pub(crate) fn new_global(fallback_workspace: PathBuf) -> Self {
        Self::with_data_dir(fallback_workspace, WorkspaceDataDir::Global)
    }

    pub(crate) fn new_isolated(fallback_workspace: PathBuf) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("zhuye-ws-isolated-")
            .tempdir()
            .expect("create isolated workspace data dir");
        Self::with_data_dir(fallback_workspace, WorkspaceDataDir::Isolated(dir))
    }

    fn with_data_dir(fallback_workspace: PathBuf, data_dir: WorkspaceDataDir) -> Self {
        Self {
            fallback_workspace,
            data_dir,
            selection: RwLock::new(WorkspaceSelection::Default),
            additional_dirs: RwLock::new(Vec::new()),
            history_lock: Mutex::new(()),
            desktop_prefs: desktop_prefs::DesktopPrefsStore::new(),
        }
    }

    fn workspaces_file(&self) -> Option<PathBuf> {
        self.data_dir.resolve("workspaces.json")
    }

    fn desktop_prefs_file(&self) -> Option<PathBuf> {
        self.data_dir.resolve("desktop.json")
    }

    /// 返回当前实例的 `remote.toml` 路径（隔离测试落实例 `TempDir`）。
    pub(crate) fn remote_config_file(&self) -> Option<PathBuf> {
        self.data_dir.resolve("remote.toml")
    }

    /// 返回当前实例的 Autopilot 驱动互斥锁路径（隔离测试落实例 `TempDir`）。
    pub(crate) fn autopilot_lock_path(&self) -> PathBuf {
        match &self.data_dir {
            WorkspaceDataDir::Global => {
                zhuye_config::paths::data_path_or_relative(&["autopilot", "driver.lock"])
            }
            WorkspaceDataDir::Isolated(dir) => dir.path().join("autopilot").join("driver.lock"),
        }
    }

    /// 当前工作区数据是否处于隔离测试临时目录。
    pub(crate) fn is_isolated(&self) -> bool {
        matches!(self.data_dir, WorkspaceDataDir::Isolated(_))
    }

    /// 返回当前实例的 `config.toml` 路径（隔离测试落实例 `TempDir`）。
    pub(crate) fn config_file_path(&self) -> Option<PathBuf> {
        match &self.data_dir {
            WorkspaceDataDir::Global => zhuye_config::default_config_path(),
            WorkspaceDataDir::Isolated(dir) => Some(dir.path().join("config.toml")),
        }
    }

    /// 返回当前实例的 `model-providers-ui.json` 侧车路径（隔离测试落实例 `TempDir`）。
    pub(crate) fn providers_catalog_path(&self) -> PathBuf {
        match &self.data_dir {
            WorkspaceDataDir::Global => {
                crate::services::models::ModelProvidersUiCatalog::default_path()
            }
            WorkspaceDataDir::Isolated(dir) => dir.path().join("model-providers-ui.json"),
        }
    }

    /// 返回当前生效的工作区运行目录（未指定时回落构造期 cwd；无归属时回落安全默认目录）。
    pub(crate) fn workspace(&self) -> PathBuf {
        match &*self.selection.read() {
            WorkspaceSelection::Default => self.fallback_workspace.clone(),
            WorkspaceSelection::Assigned(path) => path.clone(),
            WorkspaceSelection::Unassigned => unassigned_runtime_dir(),
        }
    }

    /// 返回当前显式选中的工作区目录；处于「无归属工作区」态或占位路径时返回 `None`。
    pub(crate) fn active_workspace(&self) -> Option<PathBuf> {
        if self.is_unassigned() {
            return None;
        }
        let ws = self.workspace();
        let text = ws.to_string_lossy();
        (!is_placeholder_workspace_path(&text)).then_some(ws)
    }

    /// 当前是否处于显式「不属于任何工作区」状态。
    pub(crate) fn is_unassigned(&self) -> bool {
        matches!(*self.selection.read(), WorkspaceSelection::Unassigned)
    }

    pub(crate) fn set_assigned(&self, path: PathBuf) {
        *self.selection.write() = WorkspaceSelection::Assigned(path);
    }

    /// 切换为「无归属工作区」草稿/会话态并清空附加目录集。
    pub(crate) fn set_unassigned(&self) {
        *self.selection.write() = WorkspaceSelection::Unassigned;
        self.additional_dirs.write().clear();
    }

    pub(crate) fn set_additional_dirs(&self, dirs: Vec<PathBuf>) {
        *self.additional_dirs.write() = dirs;
    }

    pub(crate) fn additional_dirs(&self) -> Vec<PathBuf> {
        self.additional_dirs.read().clone()
    }

    /// 启动恢复：从本实例关联的 `workspaces.json` 挑选最近使用的非隐藏目录；
    /// 无历史、全部隐藏或路径失效时在根 cwd 场景切入无归属态。
    pub(crate) fn restore_last_used(&self) {
        let Some(file) = self.workspaces_file() else {
            return;
        };
        let raw = match std::fs::read_to_string(&file) {
            Ok(raw) => raw,
            Err(_) => {
                if std::env::current_dir()
                    .ok()
                    .is_some_and(|cwd| cwd == Path::new("/"))
                {
                    self.set_unassigned();
                }
                return;
            }
        };
        match history::pick_last_used(&raw) {
            Some(path) => self.set_assigned(path),
            None => self.set_unassigned(),
        }
    }

    pub(crate) fn list_history(&self) -> HostResult<Vec<WorkspaceInfo>> {
        let _guard = self.history_lock.lock();
        let path = self.workspaces_file().ok_or_else(|| HostError {
            msg: "no HOME dir".into(),
        })?;
        let list = history::read_history(&path)?;
        Ok(list)
    }

    pub(crate) fn record_workspace_used(&self, path: &Path, unhide: bool) {
        let Some(hist) = self.workspaces_file() else {
            return;
        };
        let _guard = self.history_lock.lock();
        let raw_path = path.display().to_string();
        let label = path
            .file_name()
            .map_or_else(|| raw_path.clone(), |n| n.to_string_lossy().into_owned());
        let entry = WorkspaceInfo {
            path: raw_path,
            label,
            last_used: history::unix_now(),
            session_count: 0,
            hidden: false,
            remote_host: None,
        };
        if let Err(e) = history::upsert_history(&hist, entry, unhide) {
            tracing::warn!("[zhuye-gui] persist workspace history failed: {}", e.msg);
        }
    }

    /// 登记经 SSH 控制的远端工作区历史条目（供侧栏与工作区选择器持久化展示）。
    pub(crate) fn record_remote_workspace_used(
        &self,
        remote_host: &str,
        remote_cwd: &str,
        unhide: bool,
    ) {
        let host = remote_host.trim();
        let norm_path = history::normalize_remote_path(remote_cwd);
        if host.is_empty() || is_placeholder_workspace_path(&norm_path) {
            return;
        }
        let Some(hist) = self.workspaces_file() else {
            return;
        };
        let _guard = self.history_lock.lock();
        let label = norm_path
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or(&norm_path)
            .to_string();
        let entry = WorkspaceInfo {
            path: norm_path,
            label,
            last_used: history::unix_now(),
            session_count: 0,
            hidden: false,
            remote_host: Some(host.to_string()),
        };
        if let Err(e) = history::upsert_history(&hist, entry, unhide) {
            tracing::warn!(
                "[zhuye-gui] persist remote workspace history failed: {}",
                e.msg
            );
        }
    }

    pub(crate) fn hide_workspace_entry(
        &self,
        path: String,
        remote_host: Option<String>,
    ) -> HostResult<()> {
        let _guard = self.history_lock.lock();
        let file = self.workspaces_file().ok_or_else(|| HostError {
            msg: "no HOME dir".into(),
        })?;
        history::hide_workspace_entry_in_file(&file, path, remote_host)
    }

    pub(crate) fn register_imported_workspaces(&self, workspaces: &[String]) -> HostResult<usize> {
        let _guard = self.history_lock.lock();
        let Some(file) = self.workspaces_file() else {
            return Ok(0);
        };
        history::register_imported_workspaces_in(&file, workspaces)
    }

    pub(crate) fn active_agent(&self) -> String {
        let path = self.desktop_prefs_file();
        self.desktop_prefs.active_agent(path.as_deref())
    }

    pub(crate) fn set_active_agent(&self, name: &str) -> anyhow::Result<()> {
        let path = self.desktop_prefs_file();
        self.desktop_prefs.set_active_agent(path.as_deref(), name)
    }

    pub(crate) fn agents_md_max_bytes(&self) -> Option<usize> {
        let path = self.desktop_prefs_file();
        self.desktop_prefs.agents_md_max_bytes(path.as_deref())
    }

    pub(crate) fn set_menu_locale(&self, locale: &str) -> anyhow::Result<String> {
        let path = self.desktop_prefs_file();
        self.desktop_prefs.set_menu_locale(path.as_deref(), locale)
    }
}

/// 无工作区会话的底层运行时目录（置于数据目录 `scratch/` 子目录，避免终端 cwd 落入存放配置与密钥的根目录）。
fn unassigned_runtime_dir() -> PathBuf {
    let dir = zhuye_config::paths::data_path(&["scratch"])
        .unwrap_or_else(|| std::env::temp_dir().join("zhuye-unassigned"));
    if let Err(err) = std::fs::create_dir_all(&dir) {
        tracing::warn!(
            path = %dir.display(),
            error = %err,
            "创建无工作区运行目录失败，回退至系统临时目录"
        );
        return std::env::temp_dir();
    }
    dir
}

/// 在 `MinimalAgent` 上暴露收窄后的实例级工作区与桌面偏好操作接口。
impl MinimalAgent {
    /// 返回当前生效的运行工作区路径（回落构造期工作区或无归属运行目录）。
    pub fn workspace(&self) -> PathBuf {
        self.inner.host_workspace.workspace()
    }

    /// 更新当前实例的活跃工作区（仅影响本 `MinimalAgent` 实例及其克隆）。
    pub fn set_workspace(&self, path: PathBuf) {
        self.inner.host_workspace.set_assigned(path);
    }

    /// 返回当前显式选中的工作区目录；处于「无归属工作区」态或占位路径时返回 `None`。
    pub fn active_workspace(&self) -> Option<PathBuf> {
        self.inner.host_workspace.active_workspace()
    }

    /// 当前是否处于「不属于任何工作区」的无归属模式。
    pub fn is_unassigned_workspace(&self) -> bool {
        self.inner.host_workspace.is_unassigned()
    }

    /// 启动恢复：读取本实例关联的 `workspaces.json` 并还原最近使用的可见工作区。
    pub fn restore_last_used_workspace(&self) {
        self.inner.host_workspace.restore_last_used();
    }

    pub(crate) fn set_unassigned_workspace(&self) {
        self.inner.host_workspace.set_unassigned();
    }

    pub(crate) fn additional_dirs(&self) -> Vec<PathBuf> {
        self.inner.host_workspace.additional_dirs()
    }

    pub(crate) fn set_additional_dirs(&self, dirs: Vec<PathBuf>) {
        self.inner.host_workspace.set_additional_dirs(dirs);
    }

    pub(crate) fn active_agent(&self) -> String {
        self.inner.host_workspace.active_agent()
    }

    pub(crate) fn set_active_agent(&self, name: &str) -> anyhow::Result<()> {
        self.inner.host_workspace.set_active_agent(name)
    }

    pub(crate) fn agents_md_max_bytes(&self) -> Option<usize> {
        self.inner.host_workspace.agents_md_max_bytes()
    }
}
