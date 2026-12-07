//! 实例级桌面端偏好存储（`desktop.json`）：活跃 agent、AGENTS.md 上限与菜单语言。
//!
//! 核心的 `ZhuyeConfig` 不承载 `[active].agent`，且配置写回会重新序列化 TOML；
//! 因此桌面专属偏好独立持久化于 `$ZHUYE_HOME/desktop.json`（测试隔离实例落独立临时目录），
//! 默认活跃 agent 与 CLI 一致为 `"default"`。

use std::path::Path;

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

/// 缺省活跃 agent 名（与 CLI 的 `--agent` 缺省一致）。
pub const DEFAULT_ACTIVE_AGENT: &str = "default";

/// 桌面端偏好文件内容。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct DesktopPrefs {
    /// 活跃 agent 定义名（缺省 `"default"`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_agent: Option<String>,
    /// AGENTS.md 单文件注入字节上限（字节），缺省 `None` = 完整注入。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agents_md_max_bytes: Option<usize>,
    /// 原生菜单 / 托盘语言（`"en"` / `"zh-CN"`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    menu_locale: Option<String>,
    /// 保留未来或未知字段，避免局部更新丢配置。
    #[serde(flatten)]
    other: std::collections::BTreeMap<String, serde_json::Value>,
}

/// 实例级桌面偏好存取器。
pub(super) struct DesktopPrefsStore {
    active_agent: RwLock<String>,
    write_lock: Mutex<()>,
}

impl DesktopPrefsStore {
    pub(super) fn new() -> Self {
        Self {
            active_agent: RwLock::new(DEFAULT_ACTIVE_AGENT.to_string()),
            write_lock: Mutex::new(()),
        }
    }

    /// 读当前活跃 agent 名（实例内缓存优先，未覆写时回读磁盘偏好）。
    pub(super) fn active_agent(&self, prefs_path: Option<&Path>) -> String {
        let mut active = self.active_agent.write();
        if *active != DEFAULT_ACTIVE_AGENT {
            return active.clone();
        }
        if let Some(name) = read_prefs(prefs_path)
            .active_agent
            .filter(|n| !n.is_empty())
        {
            *active = name;
        }
        active.clone()
    }

    /// 校验并持久化活跃 agent 名，写盘失败时保持原缓存不变。
    pub(super) fn set_active_agent(
        &self,
        prefs_path: Option<&Path>,
        name: &str,
    ) -> anyhow::Result<()> {
        let name = validate_agent_name(name)?;
        let path = prefs_path.ok_or_else(|| anyhow::anyhow!("no HOME dir for desktop prefs"))?;
        let _guard = self.write_lock.lock();
        let mut active = self.active_agent.write();
        persist_active_agent(path, name, &mut active)
    }

    /// AGENTS.md 单文件注入字节上限；未配置返回 `None`。
    pub(super) fn agents_md_max_bytes(&self, prefs_path: Option<&Path>) -> Option<usize> {
        read_prefs(prefs_path).agents_md_max_bytes
    }

    /// 持久化原生菜单 / 托盘语言并返回落盘值。
    pub(super) fn set_menu_locale(
        &self,
        prefs_path: Option<&Path>,
        locale: &str,
    ) -> anyhow::Result<String> {
        let path = prefs_path.ok_or_else(|| anyhow::anyhow!("no HOME dir for desktop prefs"))?;
        let _guard = self.write_lock.lock();
        let mut prefs = read_prefs_for_update(path)?;
        prefs.menu_locale = Some(locale.to_string());
        write_prefs(path, &prefs)?;
        Ok(locale.to_string())
    }
}

pub(super) fn validate_agent_name(name: &str) -> anyhow::Result<&str> {
    let name = name.trim();
    if name.is_empty() {
        anyhow::bail!("agent name cannot be empty");
    }
    // 名字会拼入 `.zhuye/agent-memory/<name>/`，必须拦截路径穿越。
    if name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
        || name == ".."
        || name.starts_with("../")
    {
        anyhow::bail!("agent name contains invalid characters: {name:?}");
    }
    Ok(name)
}

pub(super) fn persist_active_agent(
    path: &Path,
    name: &str,
    active: &mut String,
) -> anyhow::Result<()> {
    let mut prefs = read_prefs_for_update(path)?;
    prefs.active_agent = Some(name.to_string());
    write_prefs(path, &prefs)?;
    *active = name.to_string();
    Ok(())
}

fn read_prefs(path: Option<&Path>) -> DesktopPrefs {
    let Some(path) = path else {
        return DesktopPrefs::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return DesktopPrefs::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn read_prefs_for_update(path: &Path) -> anyhow::Result<DesktopPrefs> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<DesktopPrefs>(&raw).map_err(|error| {
            anyhow::anyhow!("invalid desktop preferences {}: {error}", path.display())
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(DesktopPrefs::default()),
        Err(error) => Err(error.into()),
    }
}

fn write_prefs(path: &Path, prefs: &DesktopPrefs) -> anyhow::Result<()> {
    crate::persistence::write_atomic(path, serde_json::to_string_pretty(prefs)?.as_bytes())?;
    Ok(())
}
