//! 随桌面安装包分发的内置插件启动预装器（幂等首次种子安装与安全升级）。
//!
//! 构建期由 `scripts/fetch-builtin-plugins.sh` + `scripts/build.sh` 下载并随包分发的插件
//! 按平台存放在：
//! - macOS: `<app>/Contents/Resources/plugins/`
//! - Linux: `<prefix>/share/zhuye-desktop/plugins/` 或 `<exe_dir>/plugins/`
//! - Windows: `<exe_dir>\plugins\`
//! - 开发/测试覆盖：`ZHUYE_BUNDLED_PLUGINS_DIR`
//!
//! 启动阶段遵循一次性幂等原则：在 `<plugins_root>/bundled-seeded.json` 记录各插件已种子化的
//! 最高版本；仅当随包版本高于已种子化版本且高于用户当前已安装版本时安装并启用，
//! 绝不覆盖或重新启用用户后续自主升级、停用或卸载过的插件。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use zhuye_plugin::manifest::PluginManifest;
use zhuye_plugin::{MarketplaceName, PluginId, PluginManager, PluginScope};

use crate::error::{HostError, HostResult};
use crate::persistence::write_atomic;
use crate::state::MinimalAgent;

/// 显式覆盖内置插件来源目录的环境变量（测试或自定义打包用）。
pub const BUNDLED_PLUGINS_DIR_ENV: &str = "ZHUYE_BUNDLED_PLUGINS_DIR";
/// 默认记录随包预装进度的状态文件名（存放于插件根目录下）。
const SEEDED_STATE_FILENAME: &str = "bundled-seeded.json";

/// 单次启动预装扫描结果摘要。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeedOutcome {
    pub seeded_ids: Vec<String>,
    pub skipped: Vec<String>,
}

fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches('v')
            .split('.')
            .map(|p| p.split('-').next().unwrap_or(p).parse::<u64>().unwrap_or(0))
            .collect()
    };
    parse(a) > parse(b)
}

/// 按“环境变量 → 跨平台应用包相对路径”探测随安装包附带的插件目录。
pub(crate) fn discover_bundled_plugins_dir(exe_path: Option<&Path>) -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var(BUNDLED_PLUGINS_DIR_ENV) {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                return Some(p.canonicalize().unwrap_or(p));
            }
            return None;
        }
    }
    let exe_dir = exe_path.and_then(Path::parent)?;
    // `cargo test` 编译期二进制位于 `target/<prof>/deps/`，避免扫描开发工作区或 target 残留目录。
    if exe_dir.file_name().and_then(|n| n.to_str()) == Some("deps") {
        return None;
    }
    let candidates = [
        exe_dir.join("../Resources/plugins"),
        exe_dir.join("../share/zhuye-desktop/plugins"),
        exe_dir.join("plugins"),
    ];
    candidates
        .into_iter()
        .find(|p| p.is_dir())
        .map(|p| p.canonicalize().unwrap_or(p))
}

fn load_seeded_state(state_file: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(state_file)
        .ok()
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

fn save_seeded_state(state_file: &Path, state: &HashMap<String, String>) -> HostResult<()> {
    if let Some(parent) = state_file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| HostError {
            msg: format!("创建 builtin 插件状态目录失败: {e}"),
        })?;
    }
    let json = serde_json::to_vec_pretty(state).map_err(|e| HostError {
        msg: format!("序列化 bundled-seeded.json 失败: {e}"),
    })?;
    write_atomic(state_file, &json).map_err(|e| HostError {
        msg: format!("写入 bundled-seeded.json 失败: {e}"),
    })
}

fn is_explicitly_disabled(plugin_name: &str, plugin_id: &str, disabled_plugins: &[String]) -> bool {
    disabled_plugins
        .iter()
        .any(|item| item == plugin_id || item.split('@').next() == Some(plugin_name))
}

/// 将 `bundled_root/<name>/` 下尚未预装或需要随包升级的插件幂等写入 `plugins_root`。
pub(crate) fn seed_bundled_plugins_into(
    bundled_root: &Path,
    plugins_root: &Path,
    disabled_plugins: &[String],
) -> HostResult<SeedOutcome> {
    let Ok(entries) = std::fs::read_dir(bundled_root) else {
        return Ok(SeedOutcome::default());
    };
    let mut plugin_dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("plugin.toml").is_file())
        .collect();
    plugin_dirs.sort();
    if plugin_dirs.is_empty() {
        return Ok(SeedOutcome::default());
    }

    let state_file = plugins_root.join(SEEDED_STATE_FILENAME);
    let mut seeded = load_seeded_state(&state_file);
    let mut manager = PluginManager::load(plugins_root.to_path_buf()).map_err(|e| HostError {
        msg: format!("加载插件管理器失败: {e}"),
    })?;
    let enabled_empty = HashSet::new();
    let installed_entries: HashMap<String, (PluginId, String)> = manager
        .list_with_enabled(&enabled_empty)
        .into_iter()
        .map(|(id, entry, _)| (id.name().to_string(), (id, entry.version)))
        .collect();

    let mkt = MarketplaceName::inline();
    let mut outcome = SeedOutcome::default();
    let mut state_dirty = false;
    let mut manager_dirty = false;

    for dir in plugin_dirs {
        let Ok(raw_manifest) = std::fs::read_to_string(dir.join("plugin.toml")) else {
            continue;
        };
        let Ok(manifest) = toml::from_str::<PluginManifest>(&raw_manifest) else {
            tracing::warn!(path = %dir.display(), "跳过无法解析清单的随包内置插件");
            continue;
        };
        let name = manifest.name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let bundled_ver = manifest
            .version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("0.1.0")
            .to_string();

        let seeded_higher_or_eq = seeded
            .get(&name)
            .is_some_and(|sv| !version_gt(&bundled_ver, sv));
        if seeded_higher_or_eq {
            outcome.skipped.push(name);
            continue;
        }

        let installed = installed_entries.get(&name);
        let installed_higher_or_eq = installed.is_some_and(|(_, iv)| !version_gt(&bundled_ver, iv));
        if installed_higher_or_eq {
            // 用户已自主安装更新版本：记录已见随包版本以免反复扫描，但绝不降级覆盖用户版本。
            seeded.insert(name.clone(), bundled_ver);
            state_dirty = true;
            outcome.skipped.push(name);
            continue;
        }

        // 若本地已安装更低版本的同名随包插件，先卸载旧条目以便写入新版目录。
        if let Some((old_id, _)) = installed {
            let _ = manager.uninstall(old_id, PluginScope::User);
        }

        match manager.install_local(&dir, &mkt, PluginScope::User) {
            Ok((pid, _)) => {
                let id_str = pid.as_str().to_string();
                seeded.insert(name.clone(), bundled_ver);
                state_dirty = true;
                manager_dirty = true;
                if !is_explicitly_disabled(&name, &id_str, disabled_plugins) {
                    outcome.seeded_ids.push(id_str);
                }
            }
            Err(err) => {
                tracing::warn!(plugin = %name, error = %err, "随包内置插件首次安装失败");
            }
        }
    }

    if manager_dirty {
        manager.save().map_err(|e| HostError {
            msg: format!("保存预装插件状态失败: {e}"),
        })?;
    }
    if state_dirty {
        save_seeded_state(&state_file, &seeded)?;
    }
    Ok(outcome)
}

/// 在桌面启动初始化早期幂等预装随包内置插件，并将初次启用的插件写入持久化配置。
pub async fn seed_bundled_plugins_for_agent(agent: &MinimalAgent) -> HostResult<SeedOutcome> {
    let exe_path = std::env::current_exe().ok();
    let Some(bundled_dir) = discover_bundled_plugins_dir(exe_path.as_deref()) else {
        return Ok(SeedOutcome::default());
    };
    let Some(plugins_root) = zhuye_plugin::default_plugins_root() else {
        return Ok(SeedOutcome::default());
    };

    let disabled_snapshot = agent.inner.cfg.read().plugins.disabled_plugins.clone();
    let outcome = {
        let _config_write = agent.inner.config_write_lock.lock().await;
        let _mount = agent.inner.plugin_mount_lock.lock().await;
        let _disk = super::plugin_disk_lock().await;
        seed_bundled_plugins_into(&bundled_dir, &plugins_root, &disabled_snapshot)?
    };

    if !outcome.seeded_ids.is_empty() {
        let to_enable = outcome.seeded_ids.clone();
        crate::state::config_tx::mutate_config_checked(
            agent,
            crate::state::config_tx::ReloadMode::PersistOnly,
            crate::state::config_tx::CatalogSync::ReconcileFromConfig,
            move |cfg| {
                let mut changed = false;
                for id in &to_enable {
                    let canonical = PluginId::parse_user_input(id)
                        .map(|p| p.to_string())
                        .unwrap_or_else(|_| id.clone());
                    let bare = canonical.split('@').next().unwrap_or(&canonical);
                    if is_explicitly_disabled(bare, &canonical, &cfg.plugins.disabled_plugins) {
                        continue;
                    }
                    let already = cfg.plugins.enabled_plugins.iter().any(|existing| {
                        PluginId::parse_user_input(existing)
                            .map(|p| p.as_str() == canonical)
                            .unwrap_or_else(|_| existing == &canonical)
                    });
                    if !already {
                        cfg.plugins.enabled_plugins.push(canonical);
                        changed = true;
                    }
                }
                if changed {
                    Ok(crate::state::config_tx::TxStep::Commit(()))
                } else {
                    Ok(crate::state::config_tx::TxStep::Unchanged(()))
                }
            },
        )
        .await?;
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_bundled_plugin(root: &Path, name: &str, version: &str) {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("plugin.toml"),
            format!(
                "name = \"{name}\"\nversion = \"{version}\"\ndescription = \"bundled {name}\"\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn seed_is_idempotent_respects_uninstall_and_never_downgrades_user_upgrade() {
        let tmp = tempfile::tempdir().unwrap();
        let bundled = tmp.path().join("bundled");
        let plugins_root = tmp.path().join("user-plugins");
        write_bundled_plugin(&bundled, "kms", "0.1.0");
        write_bundled_plugin(&bundled, "shell", "0.1.0");

        // 1. 首次启动：两项均被预装并标记待启用。
        let first = seed_bundled_plugins_into(&bundled, &plugins_root, &[]).unwrap();
        assert_eq!(
            first.seeded_ids,
            vec!["kms@inline".to_string(), "shell@inline".to_string()]
        );

        // 2. 二次启动：幂等跳过。
        let second = seed_bundled_plugins_into(&bundled, &plugins_root, &[]).unwrap();
        assert!(second.seeded_ids.is_empty());
        assert_eq!(second.skipped, vec!["kms".to_string(), "shell".to_string()]);

        // 3. 模拟用户卸载 shell：同版本下再次启动不得重装。
        let mut mgr = PluginManager::load(plugins_root.clone()).unwrap();
        let shell_id = PluginId::parse_user_input("shell@inline").unwrap();
        mgr.uninstall(&shell_id, PluginScope::User).unwrap();
        mgr.save().unwrap();
        let after_uninstall = seed_bundled_plugins_into(&bundled, &plugins_root, &[]).unwrap();
        assert!(after_uninstall.seeded_ids.is_empty());

        // 4. 模拟用户自行升级 kms 至 0.5.0；即使随包更新至 0.2.0 也不应覆盖用户更高版本。
        let kms_id = PluginId::parse_user_input("kms@inline").unwrap();
        mgr.uninstall(&kms_id, PluginScope::User).unwrap();
        let user_upgrade_src = tmp.path().join("user-kms");
        write_bundled_plugin(&user_upgrade_src, "kms", "0.5.0");
        let mkt = MarketplaceName::inline();
        mgr.install_local(user_upgrade_src.join("kms"), &mkt, PluginScope::User)
            .unwrap();
        mgr.save().unwrap();

        write_bundled_plugin(&bundled, "kms", "0.2.0");
        let no_downgrade = seed_bundled_plugins_into(&bundled, &plugins_root, &[]).unwrap();
        assert!(no_downgrade.seeded_ids.is_empty());
        let mgr_check = PluginManager::load(plugins_root.clone()).unwrap();
        let kms_installed = mgr_check
            .list_with_enabled(&HashSet::new())
            .into_iter()
            .find(|(id, _, _)| id.name() == "kms")
            .unwrap();
        assert_eq!(kms_installed.1.version, "0.5.0");

        // 5. 当应用升级并携带更新版本 shell@0.2.0 或在装新版替换旧版时，可安全升级预装。
        write_bundled_plugin(&bundled, "shell", "0.2.0");
        let app_upgrade = seed_bundled_plugins_into(&bundled, &plugins_root, &[]).unwrap();
        assert_eq!(app_upgrade.seeded_ids, vec!["shell@inline".to_string()]);
        write_bundled_plugin(&bundled, "shell", "0.3.0");
        let app_upgrade_installed =
            seed_bundled_plugins_into(&bundled, &plugins_root, &[]).unwrap();
        assert_eq!(
            app_upgrade_installed.seeded_ids,
            vec!["shell@inline".to_string()]
        );
    }

    #[test]
    fn discovers_bundled_plugins_dir_across_bundle_layouts() {
        let tmp = tempfile::tempdir().unwrap();
        // macOS .app 布局：<app>/Contents/MacOS/zhuye-desktop -> <app>/Contents/Resources/plugins
        let mac_exe = tmp.path().join("ZhuYe.app/Contents/MacOS/zhuye-desktop");
        std::fs::create_dir_all(mac_exe.parent().unwrap()).unwrap();
        let mac_plugins = tmp.path().join("ZhuYe.app/Contents/Resources/plugins");
        std::fs::create_dir_all(&mac_plugins).unwrap();
        assert_eq!(
            discover_bundled_plugins_dir(Some(&mac_exe)),
            Some(mac_plugins.canonicalize().unwrap())
        );

        // Linux FHS / AppImage 布局：<root>/usr/bin/zhuye-desktop -> <root>/usr/share/zhuye-desktop/plugins
        let linux_exe = tmp.path().join("AppDir/usr/bin/zhuye-desktop");
        std::fs::create_dir_all(linux_exe.parent().unwrap()).unwrap();
        let linux_plugins = tmp.path().join("AppDir/usr/share/zhuye-desktop/plugins");
        std::fs::create_dir_all(&linux_plugins).unwrap();
        assert_eq!(
            discover_bundled_plugins_dir(Some(&linux_exe)),
            Some(linux_plugins.canonicalize().unwrap())
        );

        // Windows 便携/安装目录布局：<app>\zhuye-desktop.exe -> <app>\plugins
        let win_exe = tmp.path().join("WinApp/zhuye-desktop.exe");
        std::fs::create_dir_all(win_exe.parent().unwrap()).unwrap();
        let win_plugins = tmp.path().join("WinApp/plugins");
        std::fs::create_dir_all(&win_plugins).unwrap();
        assert_eq!(
            discover_bundled_plugins_dir(Some(&win_exe)),
            Some(win_plugins.canonicalize().unwrap())
        );

        // Cargo 测试 deps 目录应跳过
        let test_exe = tmp.path().join("target/debug/deps/unit_test");
        std::fs::create_dir_all(test_exe.parent().unwrap()).unwrap();
        std::fs::create_dir_all(test_exe.parent().unwrap().join("plugins")).unwrap();
        if std::env::var_os(BUNDLED_PLUGINS_DIR_ENV).is_none() {
            assert_eq!(discover_bundled_plugins_dir(Some(&test_exe)), None);
        }
    }
}
