//! 用户偏好审批服务 —— `preference` 工具观察结果的确认面。
//!
//! 模型侧 `preference` 工具(`state/exec_tools.rs` 注册)只能把偏好记为
//! pending;accept / reject / forget 是**用户侧**的审批门(与 CLI
//! `zhuye preference …` 同一判定源 `zhuye_memory::update_preferences`,
//! 跨进程锁共享)。active 之前偏好不参与注入 —— 没有这个面,模型观察到
//! 的偏好永远无法生效。

use serde::Serialize;
use zhuye_memory::{load_preferences, update_preferences};

use crate::error::{HostError, HostResult};

/// `$ZHUYE_HOME/preferences.json` —— 与 `M4BootstrapOutput.preferences_path`
/// 同源(`zhuye_config` 数据目录)。
fn preferences_path() -> std::path::PathBuf {
    zhuye_config::paths::data_path_or_relative(&[]).join("preferences.json")
}

/// 一条偏好的前端投影。
#[derive(Debug, Clone, Serialize)]
pub struct PreferenceInfo {
    pub key: String,
    pub value: String,
    pub observations: usize,
    /// `pending` / `active` / `rejected`。
    pub status: String,
    pub evidence: Vec<String>,
}

fn map_pref(pref: &zhuye_memory::Preference) -> PreferenceInfo {
    PreferenceInfo {
        key: pref.key.clone(),
        value: pref.value.clone(),
        observations: pref.observations,
        status: pref.status.as_str().to_string(),
        evidence: pref.evidence.clone(),
    }
}

fn persona_error(error: zhuye_memory::PersonaFileError) -> HostError {
    HostError {
        msg: error.to_string(),
    }
}

/// 列出全部偏好(含 pending / active / rejected,按 key 排序)。
pub fn list_preferences() -> HostResult<Vec<PreferenceInfo>> {
    let store = load_preferences(&preferences_path()).map_err(persona_error)?;
    Ok(store.all().iter().map(|p| map_pref(p)).collect())
}

/// 按 key 对偏好做一次审批动作;key 不存在返回错误。
fn apply_action(
    key: &str,
    action: impl FnOnce(&mut zhuye_memory::PreferenceStore, &str) -> bool,
) -> HostResult<()> {
    let applied = update_preferences(&preferences_path(), |store| action(store, key))
        .map_err(persona_error)?;
    if !applied {
        return Err(HostError {
            msg: format!("preference '{key}' not found"),
        });
    }
    Ok(())
}

/// 确认偏好(之后参与注入)。
pub fn accept_preference(key: &str) -> HostResult<()> {
    apply_action(key, |store, key| store.accept(key))
}

/// 拒绝偏好(不再学习)。
pub fn reject_preference(key: &str) -> HostResult<()> {
    apply_action(key, |store, key| store.reject(key))
}

/// 忘掉偏好(删除条目)。
pub fn forget_preference(key: &str) -> HostResult<()> {
    apply_action(key, |store, key| store.forget(key))
}

/// 状态排序键:pending 最前(待处理),其次 active,rejected 最后。
pub fn status_rank(status: &str) -> usize {
    match status {
        "pending" => 0,
        "active" => 1,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::agent::ensure_isolated_zhuye_home;
    use zhuye_memory::PreferenceStatus;

    /// 审批闭环:observe(经同一份文件,模拟 preference 工具)→ pending
    /// 可见 → accept 转 active → reject / forget 生效;key 不存在报错。
    #[test]
    fn preference_review_roundtrip_follows_store_semantics() {
        ensure_isolated_zhuye_home();
        let path = preferences_path();
        update_preferences(&path, |store| {
            store.observe(
                zhuye_memory::Preference::new("verbosity", "brief")
                    .with_evidence("用户多次要求简短回答"),
            );
        })
        .unwrap();

        let list = list_preferences().unwrap();
        let found = list
            .iter()
            .find(|p| p.key == "verbosity")
            .expect("pending 可见");
        assert_eq!(found.status, "pending");
        assert_eq!(found.value, "brief");
        assert_eq!(found.observations, 1);
        assert_eq!(found.evidence, vec!["用户多次要求简短回答".to_string()]);

        accept_preference("verbosity").unwrap();
        let accepted = load_preferences(&path).unwrap();
        assert_eq!(
            accepted.get("verbosity").map(|p| p.status),
            Some(PreferenceStatus::Active)
        );

        reject_preference("verbosity").unwrap();
        let rejected = load_preferences(&path).unwrap();
        assert_eq!(
            rejected.get("verbosity").map(|p| p.status),
            Some(PreferenceStatus::Rejected)
        );
        // 拒绝后工具的 observe 不再学习(同一份文件的既有语义)。
        update_preferences(&path, |store| {
            store.observe(zhuye_memory::Preference::new("verbosity", "verbose"));
        })
        .unwrap();
        assert_eq!(
            load_preferences(&path)
                .unwrap()
                .get("verbosity")
                .map(|p| p.status),
            Some(PreferenceStatus::Rejected)
        );

        forget_preference("verbosity").unwrap();
        assert!(
            list_preferences()
                .unwrap()
                .iter()
                .all(|p| p.key != "verbosity")
        );
        assert!(
            reject_preference("verbosity").is_err(),
            "key 不存在必须报错"
        );
    }
}
