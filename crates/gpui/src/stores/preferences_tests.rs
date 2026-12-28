//! `PreferencesStore` 单元测试：原子落盘、首页临时草稿隔离、旧版 Dock 迁移与下载加速偏好持久化。

use super::*;
use zhuye_desktop_host::domain::download_mirrors::MirrorMode;

#[test]
fn preferences_round_trip_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gpui-prefs.json");
    let store = PreferencesStore::load_from(Some(path.clone()));
    store.update(|d| {
        d.theme = ThemePreference::Dark;
        d.locale = Some(Locale::ZhCn);
        d.shell_ui.semantic = true;
        d.ui_prefs.font_scale = 1.5;
    });

    let reloaded = PreferencesStore::load_from(Some(path));
    let snap = reloaded.snapshot();
    assert_eq!(snap.theme, ThemePreference::Dark);
    assert_eq!(snap.locale, Some(Locale::ZhCn));
    assert!(snap.shell_ui.semantic);
    // 越界 font_scale 应被归一钳制到 1.2
    assert!((snap.ui_prefs.font_scale - 1.2).abs() < 1e-6);
}

#[test]
fn download_accel_persists_and_syncs_global_options() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gpui-prefs.json");
    let store = PreferencesStore::load_from(Some(path.clone()));
    assert_eq!(
        store.snapshot().download_accel.mode,
        MirrorMode::AutoFailover
    );

    let custom = DownloadAccelerationOptions {
        mode: MirrorMode::DirectFirst,
        custom_mirror: Some("https://gh-proxy.com/".into()),
    };
    store.set_download_accel(custom.clone());
    assert_eq!(
        zhuye_desktop_host::services::download::global_accel_options().mode,
        MirrorMode::DirectFirst
    );

    let reloaded = PreferencesStore::load_from(Some(path));
    assert_eq!(reloaded.snapshot().download_accel, custom);

    // 恢复进程全局加速配置为默认 `AutoFailover`，避免影响同进程其它用例。
    zhuye_desktop_host::services::download::set_global_accel_options(
        DownloadAccelerationOptions::default(),
    );
}

#[test]
fn new_session_draft_stays_in_memory_and_strips_legacy_disk_entry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gpui-prefs.json");
    // 模拟旧版本遗留在磁盘上的 `"__new__"` 脏草稿
    let legacy = serde_json::json!({
        "drafts": {
            "__new__": "上次任务残留的文字",
            "sess-1": "已绑定会话未发送草稿"
        }
    });
    std::fs::write(&path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

    let store = PreferencesStore::load_from(Some(path.clone()));
    assert!(
        store.read_draft(NEW_SESSION_DRAFT_KEY).is_empty(),
        "冷启动加载偏好时必须丢弃历史遗留的首页草稿"
    );
    assert_eq!(store.read_draft("sess-1"), "已绑定会话未发送草稿");

    // 进程内写入首页草稿仅保留在内存，即便触发其他偏好落盘也不得写入磁盘
    store.write_draft(NEW_SESSION_DRAFT_KEY, "当前进程首页临时文字");
    assert_eq!(
        store.read_draft(NEW_SESSION_DRAFT_KEY),
        "当前进程首页临时文字"
    );
    store.update(|d| d.theme = ThemePreference::Light);

    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(
        !raw.contains(NEW_SESSION_DRAFT_KEY),
        "首页临时草稿不得被持久化到 gpui-prefs.json: {raw}"
    );
    let reloaded = PreferencesStore::load_from(Some(path));
    assert!(reloaded.read_draft(NEW_SESSION_DRAFT_KEY).is_empty());
    assert_eq!(reloaded.read_draft("sess-1"), "已绑定会话未发送草稿");
}

#[test]
fn legacy_default_dock_tabs_migrate_to_empty_while_custom_tabs_stay() {
    let dir = tempfile::tempdir().unwrap();
    let legacy_path = dir.path().join("legacy-default.json");
    let legacy_default = serde_json::json!({
        "shellUi": {
            "dockOpen": false,
            "activeKind": "inspector",
            "openKinds": ["inspector", "browser", "leaderboards"]
        }
    });
    std::fs::write(
        &legacy_path,
        serde_json::to_vec_pretty(&legacy_default).unwrap(),
    )
    .unwrap();
    let migrated = PreferencesStore::load_from(Some(legacy_path)).snapshot();
    assert!(migrated.shell_ui.dock_tabs_v2);
    assert!(migrated.shell_ui.open_kinds.is_empty());
    assert!(migrated.shell_ui.active_kind.is_empty());

    let custom_path = dir.path().join("legacy-custom.json");
    let legacy_custom = serde_json::json!({
        "shellUi": {
            "dockOpen": true,
            "activeKind": "review",
            "openKinds": ["inspector", "review"]
        }
    });
    std::fs::write(
        &custom_path,
        serde_json::to_vec_pretty(&legacy_custom).unwrap(),
    )
    .unwrap();
    let kept = PreferencesStore::load_from(Some(custom_path)).snapshot();
    assert!(kept.shell_ui.dock_tabs_v2);
    assert_eq!(kept.shell_ui.open_kinds, vec!["inspector", "review"]);
    assert_eq!(kept.shell_ui.active_kind, "review");
}

#[test]
fn corrupt_preferences_file_creates_backup_before_defaulting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gpui-prefs.json");
    std::fs::write(&path, b"{ broken json").unwrap();

    let store = PreferencesStore::load_from(Some(path.clone()));
    assert_eq!(store.snapshot().theme, ThemePreference::System);

    let backups: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("gpui-prefs.json.corrupt."))
        .collect();
    assert_eq!(
        backups.len(),
        1,
        "损坏的偏好文件必须先生成备份: {backups:?}"
    );
    let content = std::fs::read_to_string(dir.path().join(&backups[0])).unwrap();
    assert_eq!(content, "{ broken json");
}
