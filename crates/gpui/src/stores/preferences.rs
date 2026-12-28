//! 桌面 GPUI 前端偏好与布局状态的原子 JSON 持久化（`~/.zhuye/gpui-prefs.json`）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;

use gpui_kit::{App, Global};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use zhuye_desktop_host::domain::download_mirrors::DownloadAccelerationOptions;
use zhuye_protocol::{ApprovalPolicy, PromptSelection, ReasoningEffortMirror};

use crate::i18n::{Locale, detect_locale};
use crate::theme::{ThemePreference, UiPrefs};

/// 未绑定正式会话（开屏首页新建态）的草稿键名（仅进程内暂存，不落盘，避免跨重启残留）。
pub const NEW_SESSION_DRAFT_KEY: &str = "__new__";

/// 通知偏好设置（对齐 `AgentNotifyOptions`）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotifyOptions {
    pub sound: bool,
    pub system: bool,
    pub volume: f32,
    pub only_unfocused: bool,
    pub min_duration_ms: u64,
    pub notify_approval: bool,
    pub dock_badge: bool,
}

impl Default for NotifyOptions {
    fn default() -> Self {
        Self {
            sound: false,
            system: false,
            volume: 0.4,
            only_unfocused: true,
            min_duration_ms: 60_000,
            notify_approval: true,
            dock_badge: false,
        }
    }
}

/// 需要跨重启持久化的 Shell UI 布局快照（对齐 `zhuye-harness-ui`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersistedShellUi {
    pub rail_open: bool,
    pub dock_open: bool,
    pub dock_width: u32,
    pub dock_wide: bool,
    pub term_open: bool,
    pub term_height: u32,
    pub semantic: bool,
    pub capsule_open: bool,
    pub inspector_tab: String,
    pub active_kind: String,
    pub open_kinds: Vec<String>,
    /// 标记是否已完成右侧栏默认空页签迁移（旧版 JSON 缺省反序列化为 `false`）。
    #[serde(default = "legacy_dock_tabs_v2")]
    pub dock_tabs_v2: bool,
}

const fn legacy_dock_tabs_v2() -> bool {
    false
}

/// 判定是否为旧版本未经过用户定制的出厂默认右侧栏列表。
fn is_legacy_factory_dock_tabs(shell: &PersistedShellUi) -> bool {
    !shell.dock_open
        && shell.open_kinds.len() == 3
        && shell.open_kinds[0] == "inspector"
        && shell.open_kinds[1] == "browser"
        && shell.open_kinds[2] == "leaderboards"
}

impl Default for PersistedShellUi {
    fn default() -> Self {
        Self {
            rail_open: true,
            dock_open: false,
            dock_width: 440,
            dock_wide: false,
            term_open: false,
            term_height: 220,
            semantic: false,
            capsule_open: false,
            inspector_tab: "overview".to_string(),
            active_kind: String::new(),
            open_kinds: Vec::new(),
            dock_tabs_v2: true,
        }
    }
}

/// 完整持久化偏好结构体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GpuiPrefsData {
    pub theme: ThemePreference,
    pub locale: Option<Locale>,
    /// 当前激活的社区主题包 ID（`ext:<plugin>:<theme>`，空则使用内置 Warm Graphite）。
    pub active_theme_id: Option<String>,
    /// 当前激活的社区语言包 BCP-47 代码（空则使用内置双语 `en` / `zh-CN`）。
    pub active_locale_code: Option<String>,
    /// 用户手动固定到标题栏的插件快捷动作 ID（上限 3 项）。
    pub pinned_title_actions: Vec<String>,
    /// 各插件自由 UI 布局偏好（停靠、折叠态等）。
    pub plugin_ui_prefs: BTreeMap<String, serde_json::Value>,
    pub ui_prefs: UiPrefs,
    pub notify: NotifyOptions,
    pub download_accel: DownloadAccelerationOptions,
    pub auto_failover: bool,
    pub approval_policies: BTreeMap<String, ApprovalPolicy>,
    pub permission_modes: BTreeMap<String, String>,
    pub prompt_selections: BTreeMap<String, PromptSelection>,
    pub efforts: BTreeMap<String, ReasoningEffortMirror>,
    /// 最近一次由用户显式选择的审批策略（供新建会话默认继承，不随历史会话回放覆盖）。
    pub last_approval_policy: Option<ApprovalPolicy>,
    /// 最近一次由用户显式选择的权限模式（不含临时 `plan` 态）。
    pub last_permission_mode: Option<String>,
    /// 最近一次由用户显式选择的思考强度（供新建会话默认继承）。
    pub last_effort: Option<ReasoningEffortMirror>,
    /// 最近一次由用户显式选择的提示词配置（供新建会话默认继承）。
    pub last_prompt_selection: Option<PromptSelection>,
    pub shell_ui: PersistedShellUi,
    pub drafts: BTreeMap<String, String>,
    pub lsp_enabled: BTreeMap<String, bool>,
    pub pinned_sessions: Vec<String>,
    pub pinned_workspaces: Vec<String>,
    pub workspace_aliases: BTreeMap<String, String>,
}

impl Default for GpuiPrefsData {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            locale: None,
            active_theme_id: None,
            active_locale_code: None,
            pinned_title_actions: Vec::new(),
            plugin_ui_prefs: BTreeMap::new(),
            ui_prefs: UiPrefs::default(),
            notify: NotifyOptions::default(),
            download_accel: DownloadAccelerationOptions::default(),
            auto_failover: true,
            approval_policies: BTreeMap::new(),
            permission_modes: BTreeMap::new(),
            prompt_selections: BTreeMap::new(),
            efforts: BTreeMap::new(),
            last_approval_policy: None,
            last_permission_mode: None,
            last_effort: None,
            last_prompt_selection: None,
            shell_ui: PersistedShellUi::default(),
            drafts: BTreeMap::new(),
            lsp_enabled: BTreeMap::new(),
            pinned_sessions: Vec::new(),
            pinned_workspaces: Vec::new(),
            workspace_aliases: BTreeMap::new(),
        }
    }
}

/// 进程级偏好管理器（线程安全缓存 + 原子替换写盘，可廉价 `Clone`）。
#[derive(Debug, Clone)]
pub struct PreferencesStore {
    inner: Arc<PreferencesInner>,
}

#[derive(Debug)]
struct PreferencesInner {
    path: Option<PathBuf>,
    data: Mutex<GpuiPrefsData>,
    persist_lock: Mutex<()>,
    draft_gen: AtomicU64,
    draft_flush_tx: Mutex<Option<mpsc::Sender<()>>>,
}

impl Global for PreferencesStore {}

impl PreferencesStore {
    /// 从默认用户数据路径 `~/.zhuye/gpui-prefs.json` 加载偏好。
    pub fn load_default() -> Self {
        let path = zhuye_config::paths::data_path(&["gpui-prefs.json"]);
        Self::load_from(path)
    }

    /// 从显式路径加载（测试可用临时目录注入；传 `None` 退化为纯内存存储）。
    pub fn load_from(path: Option<PathBuf>) -> Self {
        let mut data = match path.as_deref() {
            Some(p) => match std::fs::read_to_string(p) {
                Ok(raw) if !raw.trim().is_empty() => {
                    match serde_json::from_str::<GpuiPrefsData>(&raw) {
                        Ok(parsed) => parsed,
                        Err(err) => {
                            // 修复原因/依据：偏好文件损坏时先备份留证再回退默认值，避免下次保存静默覆盖丢失用户配置。
                            let ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map_or(0, |d| d.as_secs());
                            let backup = p.with_extension(format!("json.corrupt.{ts}"));
                            if let Err(copy_err) = std::fs::copy(p, &backup) {
                                tracing::error!(path = %p.display(), error = %err, copy_err = %copy_err, "gpui 偏好文件解析失败且备份失败");
                            } else {
                                tracing::error!(path = %p.display(), backup = %backup.display(), error = %err, "gpui 偏好文件解析失败，已备份并回退默认值");
                            }
                            GpuiPrefsData::default()
                        }
                    }
                }
                _ => GpuiPrefsData::default(),
            },
            None => GpuiPrefsData::default(),
        };
        data.ui_prefs = data.ui_prefs.normalized();
        // 旧版未定制的出厂默认页签列表迁移为空，展开右侧栏时再由用户通过空白新标签页按需选择。
        if !data.shell_ui.dock_tabs_v2 {
            if is_legacy_factory_dock_tabs(&data.shell_ui) {
                data.shell_ui.open_kinds.clear();
                data.shell_ui.active_kind.clear();
            }
            data.shell_ui.dock_tabs_v2 = true;
        }
        // 未建会话首页草稿仅保留在进程内存中，冷启动不从磁盘恢复，自动屏蔽历史遗留脏数据。
        data.drafts.remove(NEW_SESSION_DRAFT_KEY);
        Self {
            inner: Arc::new(PreferencesInner {
                path,
                data: Mutex::new(data),
                persist_lock: Mutex::new(()),
                draft_gen: AtomicU64::new(0),
                draft_flush_tx: Mutex::new(None),
            }),
        }
    }

    /// 只读借用内部偏好配置（零克隆读取热路径字段，避免整树深拷贝 drafts/map）。
    pub fn read<R>(&self, f: impl FnOnce(&GpuiPrefsData) -> R) -> R {
        f(&self.inner.data.lock())
    }

    /// 取只读快照副本。
    pub fn snapshot(&self) -> GpuiPrefsData {
        self.inner.data.lock().clone()
    }

    /// 解析当前生效的界面语言。
    pub fn effective_locale(&self) -> Locale {
        let guard = self.inner.data.lock();
        detect_locale(guard.locale.map(Locale::as_str))
    }

    /// 原地修改并立即原子落盘（与后台草稿刷盘共用 `persist_lock`，防止并发旧快照回写覆盖）。
    pub fn update<R>(&self, f: impl FnOnce(&mut GpuiPrefsData) -> R) -> R {
        let _persist = self.inner.persist_lock.lock();
        let mut guard = self.inner.data.lock();
        let res = f(&mut guard);
        guard.ui_prefs = guard.ui_prefs.clone().normalized();
        let snap = self.inner.path.as_ref().map(|_| guard.clone());
        drop(guard);
        if let (Some(path), Some(snap)) = (&self.inner.path, snap.as_ref())
            && let Err(err) = persist_json(path, snap)
        {
            tracing::warn!(path = %path.display(), error = %err, "持久化 gpui 偏好失败");
        }
        res
    }

    /// 仅修改内存态不立即写盘（如滑块/拖拽途中，防止高帧率 IO 抖动）。
    pub fn update_in_memory<R>(&self, f: impl FnOnce(&mut GpuiPrefsData) -> R) -> R {
        let mut guard = self.inner.data.lock();
        f(&mut guard)
    }

    /// 读取当前草稿正文（未绑定会话用 `NEW_SESSION_DRAFT_KEY`）。
    pub fn read_draft(&self, session_key: &str) -> String {
        self.inner
            .data
            .lock()
            .drafts
            .get(session_key)
            .cloned()
            .unwrap_or_default()
    }

    /// 仅更新内存态草稿，并在静默 250ms 后由后台工作线程合并落盘（避免每次击键阻塞 UI 线程）。
    pub fn write_draft_debounced(&self, session_key: &str, text: &str) {
        self.update_in_memory(|data| {
            if text.trim().is_empty() {
                data.drafts.remove(session_key);
            } else {
                data.drafts
                    .insert(session_key.to_string(), text.to_string());
            }
        });
        if session_key == NEW_SESSION_DRAFT_KEY || self.inner.path.is_none() {
            return;
        }
        self.inner.draft_gen.fetch_add(1, Ordering::Relaxed);
        let mut tx_guard = self.inner.draft_flush_tx.lock();
        if let Some(tx) = tx_guard.as_ref()
            && tx.send(()).is_ok()
        {
            return;
        }
        let (tx, rx) = mpsc::channel::<()>();
        *tx_guard = Some(tx);
        drop(tx_guard);
        let inner = Arc::downgrade(&self.inner);
        std::thread::Builder::new()
            .name("zhuye-draft-flush".to_string())
            .spawn(move || {
                const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(250);
                while rx.recv().is_ok() {
                    loop {
                        match rx.recv_timeout(DEBOUNCE) {
                            Ok(()) => continue,
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                    let Some(inner) = inner.upgrade() else {
                        return;
                    };
                    let Some(path) = inner.path.as_deref() else {
                        continue;
                    };
                    let _persist = inner.persist_lock.lock();
                    let snap = inner.data.lock().clone();
                    if let Err(err) = persist_json(path, &snap) {
                        tracing::warn!(path = %path.display(), error = %err, "后台防抖落盘草稿失败");
                    }
                }
            })
            .ok();
    }

    /// 保存或清理会话草稿（空白串自动移除；未建会话首页草稿仅存内存不落盘，避免重进桌面端残留上个任务文字）。
    pub fn write_draft(&self, session_key: &str, text: &str) {
        let apply = |data: &mut GpuiPrefsData| {
            if text.trim().is_empty() {
                data.drafts.remove(session_key);
            } else {
                data.drafts
                    .insert(session_key.to_string(), text.to_string());
            }
        };
        if session_key == NEW_SESSION_DRAFT_KEY {
            self.update_in_memory(apply);
        } else {
            self.update(apply);
        }
    }

    /// 切换指定会话的置顶状态并返回切换后的布尔结果。
    pub fn toggle_pinned_session(&self, session_id: &str) -> bool {
        self.update(|data| {
            if let Some(pos) = data.pinned_sessions.iter().position(|id| id == session_id) {
                data.pinned_sessions.remove(pos);
                false
            } else {
                data.pinned_sessions.push(session_id.to_string());
                true
            }
        })
    }

    /// 判断会话是否已置顶。
    pub fn is_pinned_session(&self, session_id: &str) -> bool {
        self.inner
            .data
            .lock()
            .pinned_sessions
            .iter()
            .any(|id| id == session_id)
    }

    /// 切换工作区置顶状态并返回最新状态。
    pub fn toggle_pinned_workspace(&self, path: &str) -> bool {
        self.update(|data| {
            if let Some(pos) = data.pinned_workspaces.iter().position(|p| p == path) {
                data.pinned_workspaces.remove(pos);
                false
            } else {
                data.pinned_workspaces.push(path.to_string());
                true
            }
        })
    }

    /// 更新工作区自定义展示别名（空白串清除并回落目录名）。
    pub fn set_workspace_alias(&self, path: &str, alias: &str) {
        self.update(|data| {
            let trimmed = alias.trim();
            if trimmed.is_empty() {
                data.workspace_aliases.remove(path);
            } else {
                data.workspace_aliases
                    .insert(path.to_string(), trimmed.to_string());
            }
        });
    }

    /// 清理被删除工作区对应的本地置顶与别名偏好。
    pub fn remove_workspace_prefs(&self, path: &str) {
        self.update(|data| {
            data.pinned_workspaces.retain(|p| p != path);
            data.workspace_aliases.remove(path);
        });
    }

    /// 持久化全局下载与更新加速策略，并同步到宿主机进程级下载配置。
    pub fn set_download_accel(&self, accel: DownloadAccelerationOptions) {
        self.update(|data| data.download_accel = accel.clone());
        zhuye_desktop_host::services::download::set_global_accel_options(accel);
    }

    /// 将当前偏好实例从 GPUI `App` 取得。
    pub fn ensure_global(cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::load_default());
        }
    }
}

fn persist_json(path: &Path, data: &GpuiPrefsData) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = if data.drafts.contains_key(NEW_SESSION_DRAFT_KEY) {
        let mut clean = data.clone();
        clean.drafts.remove(NEW_SESSION_DRAFT_KEY);
        serde_json::to_vec_pretty(&clean)?
    } else {
        serde_json::to_vec_pretty(data)?
    };
    zhuye_desktop_host::write_atomic(path, &bytes)?;
    Ok(())
}

#[cfg(test)]
#[path = "preferences_tests.rs"]
mod tests;
