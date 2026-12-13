//! 桌面应用更新检查（委托宿主机 `services::maintenance::check_update` 单一实现）。

pub use zhuye_desktop_host::services::maintenance::{UpdateInfo, compare_versions};

/// 异步请求版本检查接口并返回结构化结果（永不 panic，失败填入 `error`）。
pub async fn check_for_updates() -> UpdateInfo {
    zhuye_desktop_host::services::maintenance::check_update(env!("CARGO_PKG_VERSION")).await
}
