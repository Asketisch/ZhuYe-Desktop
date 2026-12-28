//! 桌面插件权限门控（`PermissionGate`）与 `zhuye-secrets` 加密凭据桥。

use std::collections::BTreeMap;
use std::path::PathBuf;

use parking_lot::RwLock;
use zhuye_plugin_api::{GrantedPermissions, PluginPermission, RiskLevel, TrustTier};

use crate::error::{HostError, HostResult};
use crate::persistence::{SymlinkPolicy, write_atomic_with_policy};

const PERMISSIONS_FILE: &str = "desktop-permissions.json";

/// 按插件 ID 维护用户授权记录，并在每次宿主能力调用前执行最小权限校验。
pub(crate) struct PermissionGate {
    path: Option<PathBuf>,
    grants: RwLock<BTreeMap<String, GrantedPermissions>>,
    /// 启动读取 `desktop-permissions.json` 失败（如 JSON 损坏）时置位，防止后续写盘覆盖原文件。
    corrupt_on_load: bool,
}

impl PermissionGate {
    /// 从 `$ZHUYE_HOME/plugins/desktop-permissions.json` 加载授权记录（隔离模式纯内存）。
    pub(crate) fn open(plugins_root: Option<&PathBuf>) -> Self {
        let path = plugins_root.map(|r| r.join(PERMISSIONS_FILE));
        let mut corrupt_on_load = false;
        let grants = match path.as_deref() {
            Some(p) => match std::fs::read_to_string(p) {
                Ok(raw) => match serde_json::from_str::<BTreeMap<String, GrantedPermissions>>(&raw)
                {
                    Ok(map) => map,
                    Err(err) => {
                        corrupt_on_load = true;
                        let ts = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        let backup = p.with_extension(format!("json.corrupt.{ts}"));
                        if let Err(copy_err) = std::fs::copy(p, &backup) {
                            tracing::error!(
                                path = %p.display(),
                                error = %copy_err,
                                "备份损坏的桌面插件授权文件失败"
                            );
                        }
                        tracing::error!(
                            path = %p.display(),
                            backup = %backup.display(),
                            error = %err,
                            "桌面插件授权文件损坏，已切换只读保护态避免静默覆盖历史授权"
                        );
                        BTreeMap::new()
                    }
                },
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
                Err(err) => {
                    corrupt_on_load = true;
                    tracing::error!(
                        path = %p.display(),
                        error = %err,
                        "读取桌面插件授权文件失败，已切换只读保护态"
                    );
                    BTreeMap::new()
                }
            },
            None => BTreeMap::new(),
        };
        Self {
            path,
            grants: RwLock::new(grants),
            corrupt_on_load,
        }
    }

    pub(crate) fn in_memory() -> Self {
        Self {
            path: None,
            grants: RwLock::new(BTreeMap::new()),
            corrupt_on_load: false,
        }
    }

    fn persist(&self, map: &BTreeMap<String, GrantedPermissions>) -> HostResult<()> {
        let Some(ref path) = self.path else {
            return Ok(());
        };
        // 修复原因/依据：原文件损坏或不可读时拒绝落盘，避免新授权静默擦除既有权限记录。
        if self.corrupt_on_load {
            return Err(HostError {
                msg: format!(
                    "桌面插件授权文件此前读取或解析失败，拒绝覆盖原文件（请先修复或移走 {}）",
                    path.display()
                ),
            });
        }
        let bytes = serde_json::to_vec_pretty(map).map_err(|e| HostError {
            msg: format!("序列化桌面插件授权文件失败: {e}"),
        })?;
        write_atomic_with_policy(path, SymlinkPolicy::RejectLink, |f| {
            use std::io::Write;
            f.write_all(&bytes)
        })
        .map_err(|e| HostError {
            msg: format!("写入桌面插件授权文件失败: {e}"),
        })
    }

    /// 读取某插件当前已批准的权限集合快照。
    pub(crate) fn granted_for(&self, plugin_id: &str) -> Vec<PluginPermission> {
        self.grants
            .read()
            .get(plugin_id)
            .map(|g| g.permissions.clone())
            .unwrap_or_default()
    }

    /// 判断某插件是否需要弹窗征求用户同意（新增中高风险权限，或未签名 `.wasm` 尚未针对当前版本确认）。
    pub(crate) fn needs_consent(
        &self,
        plugin_id: &str,
        version: &str,
        declared: &[PluginPermission],
        signature_verified: bool,
        has_wasm: bool,
        trust_tier: TrustTier,
    ) -> bool {
        let guard = self.grants.read();
        let existing = guard.get(plugin_id);
        // 修复原因/依据：未签名确认绑定具体版本号，避免插件升级后沿用旧版确认静默运行新代码。
        let unsigned_blocked = has_wasm
            && !signature_verified
            && matches!(trust_tier, TrustTier::Community | TrustTier::LocalDev)
            && !existing.is_some_and(|g| {
                g.unsigned_accepted && g.unsigned_accepted_version.as_deref() == Some(version)
            });
        if unsigned_blocked {
            return true;
        }
        declared.iter().any(|req| {
            if req.risk_level() == RiskLevel::Low {
                return false;
            }
            !existing.is_some_and(|g| g.permissions.iter().any(|p| p.covers(req)))
        })
    }

    /// 运行时逐次鉴权（低风险声明权限默认放行；中高风险必须显式批准）。
    pub(crate) fn check(
        &self,
        plugin_id: &str,
        declared: &[PluginPermission],
        requested: &PluginPermission,
    ) -> Result<(), String> {
        if requested.risk_level() == RiskLevel::Low {
            if declared.iter().any(|d| d.covers(requested)) {
                return Ok(());
            }
            return Err(format!(
                "插件 '{plugin_id}' 未在 desktop.toml 声明权限 {}",
                requested.canonical_id()
            ));
        }
        let guard = self.grants.read();
        let allowed = guard
            .get(plugin_id)
            .is_some_and(|g| g.permissions.iter().any(|p| p.covers(requested)));
        if allowed {
            Ok(())
        } else {
            Err(format!(
                "权限拒绝：插件 '{plugin_id}' 尚未获得授权 {}",
                requested.canonical_id()
            ))
        }
    }

    /// 记录用户批准的权限集合并持锁原子落盘（失败时回滚内存状态）。
    pub(crate) fn grant(
        &self,
        plugin_id: &str,
        version: String,
        trust_tier: TrustTier,
        permissions: Vec<PluginPermission>,
        unsigned_accepted: bool,
    ) -> HostResult<()> {
        let mut guard = self.grants.write();
        let prev = guard.insert(
            plugin_id.to_string(),
            GrantedPermissions {
                trust_tier,
                approved_version: Some(version.clone()),
                permissions,
                unsigned_accepted,
                unsigned_accepted_version: unsigned_accepted.then_some(version),
                updated_at_ms: chrono::Utc::now().timestamp_millis(),
            },
        );
        if let Err(err) = self.persist(&guard) {
            match prev {
                Some(old) => {
                    guard.insert(plugin_id.to_string(), old);
                }
                None => {
                    guard.remove(plugin_id);
                }
            }
            return Err(err);
        }
        Ok(())
    }

    /// 撤销并删除指定插件的全部授权记录（持锁原子落盘，失败时回滚内存状态）。
    pub(crate) fn revoke(&self, plugin_id: &str) -> HostResult<()> {
        let mut guard = self.grants.write();
        let prev = guard.remove(plugin_id);
        if let Err(err) = self.persist(&guard) {
            if let Some(old) = prev {
                guard.insert(plugin_id.to_string(), old);
            }
            return Err(err);
        }
        Ok(())
    }
}

/// 生成插件加密密钥库键名（避免不同插件间命名空间碰撞）。
pub(crate) fn plugin_secret_key(plugin_id: &str, key: &str) -> String {
    format!("desktop-plugin:{plugin_id}:{key}")
}

/// 读取插件命名空间下的加密密钥。
pub(crate) fn read_plugin_secret(plugin_id: &str, key: &str) -> Result<Option<String>, String> {
    let store = zhuye_secrets::SecretStore::open(zhuye_config::default_secrets_dir())
        .map_err(|e| format!("打开密钥库失败: {e}"))?;
    let full = plugin_secret_key(plugin_id, key);
    store
        .get(&full)
        .map_err(|e| format!("读取插件密钥失败: {e}"))
}

/// 写入插件命名空间下的加密密钥。
pub(crate) fn write_plugin_secret(plugin_id: &str, key: &str, value: &str) -> Result<(), String> {
    let store = zhuye_secrets::SecretStore::open(zhuye_config::default_secrets_dir())
        .map_err(|e| format!("打开密钥库失败: {e}"))?;
    let full = plugin_secret_key(plugin_id, key);
    store
        .set(&full, value)
        .map_err(|e| format!("写入插件密钥失败: {e}"))
}

/// 清理指定插件命名空间下的全部密钥条目。
pub(crate) fn delete_all_plugin_secrets(plugin_id: &str) {
    let prefix = format!("desktop-plugin:{plugin_id}:");
    if let Ok(store) = zhuye_secrets::SecretStore::open(zhuye_config::default_secrets_dir())
        && let Ok(keys) = store.list()
    {
        for k in keys {
            if k.starts_with(&prefix) {
                let _ = store.delete(&k);
            }
        }
    }
}
