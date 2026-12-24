use super::find_exact_heading_line;
use super::*;

#[test]
fn exact_line_match_rejects_prefix_and_extension() {
    let text = "## about\nabout body\n## a\na body\n";
    // key "a" 不能命中 "## about" 的前缀。
    assert_eq!(find_exact_heading_line(text, "## a"), Some((20, 24)));
    assert_eq!(find_exact_heading_line(text, "## about"), Some((0, 8)));
    assert_eq!(find_exact_heading_line(text, "## missing"), None);
}

#[test]
fn sections_can_be_created_updated_and_removed_independently() {
    let workspace = tempfile::tempdir().unwrap();
    let store = MemoryStore;
    store
        .add(
            "project",
            "one",
            "first",
            workspace.path(),
            "default",
            false,
            true,
            None,
        )
        .unwrap();
    store
        .add(
            "project",
            "two",
            "second",
            workspace.path(),
            "default",
            false,
            true,
            None,
        )
        .unwrap();
    assert!(
        store
            .add(
                "project",
                "one",
                "replace",
                workspace.path(),
                "default",
                false,
                true,
                None
            )
            .is_err()
    );
    store
        .add(
            "project",
            "one",
            "updated",
            workspace.path(),
            "default",
            false,
            false,
            None,
        )
        .unwrap();
    let entries = store.list(workspace.path(), "default").unwrap();
    let one = entries
        .iter()
        .find(|e| e.scope == "project" && e.key == "one")
        .unwrap();
    let two = entries
        .iter()
        .find(|e| e.scope == "project" && e.key == "two")
        .unwrap();
    assert_eq!(one.value, "updated");
    assert_eq!(two.value.trim_end(), "second");
    store
        .remove("project", "one", workspace.path(), "default", false, None)
        .unwrap();
    let entries = store.list(workspace.path(), "default").unwrap();
    assert!(
        !entries
            .iter()
            .any(|e| e.scope == "project" && e.key == "one")
    );
    assert!(
        entries
            .iter()
            .any(|e| e.scope == "project" && e.key == "two" && e.value.trim_end() == "second")
    );
}

#[test]
fn editing_an_unchanged_section_preserves_its_whitespace() {
    let workspace = tempfile::tempdir().unwrap();
    let store = MemoryStore;
    let path = store.path("project", workspace.path(), "default").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = "## one\ncontent with spaces  \n\n## two\nsecond\n";
    std::fs::write(&path, original).unwrap();
    let entries = store.list(workspace.path(), "default").unwrap();
    let entry = entries
        .iter()
        .find(|e| e.scope == "project" && e.key == "one")
        .unwrap();
    assert_eq!(entry.value, "content with spaces  \n");
    store
        .add(
            "project",
            "one",
            &entry.value,
            workspace.path(),
            "default",
            false,
            false,
            None,
        )
        .unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), original);
}

#[test]
fn ambiguous_or_unheaded_memory_is_editable_as_a_document() {
    let workspace = tempfile::tempdir().unwrap();
    let store = MemoryStore;
    let path = store.path("project", workspace.path(), "default").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for content in [
        "legacy text",
        "preamble\n## one\nvalue\n",
        "## one\na\n## one\nb\n",
    ] {
        std::fs::write(&path, content).unwrap();
        let entries = store.list(workspace.path(), "default").unwrap();
        let entry = entries.iter().find(|e| e.scope == "project").unwrap();
        assert_eq!(entry.key, "(all)");
        assert_eq!(entry.whole_document, Some(true));
        assert_eq!(entry.value, content);
    }
    assert!(
        store
            .add(
                "project",
                "(all)",
                "new",
                workspace.path(),
                "default",
                false,
                true,
                None
            )
            .is_err()
    );
    store
        .add(
            "project",
            "(all)",
            "updated document",
            workspace.path(),
            "default",
            true,
            false,
            None,
        )
        .unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "updated document");
    store
        .remove("project", "(all)", workspace.path(), "default", true, None)
        .unwrap();
    assert!(!path.exists());
}

#[test]
fn malformed_memory_keys_and_unreadable_files_are_rejected() {
    assert!(validate_key("heading\ninjected").is_err());
    assert!(validate_key(" padded ").is_err());
    let dir = tempfile::tempdir().unwrap();
    assert!(read_memory_file(dir.path()).is_err());
}

/// 不变量:GUI 写记忆的路径 == 运行时 pre_loop 注入记忆读的路径。
///
/// 两者都经核心的 `resolve_path` + 同一个活跃 agent 名派生,GUI 里
/// 编辑的记忆 agent 一定读得到。
#[test]
fn memory_path_matches_core_resolution() {
    let ws = PathBuf::from("/tmp/zhuye-memory-path-test");
    let data_dir = zhuye_config::paths::data_path_or_relative(&[]);
    let agent = crate::workspace::DEFAULT_ACTIVE_AGENT;
    let store = MemoryStore;
    for (scope, enum_scope) in [
        ("project", MemoryScope::Project),
        ("user", MemoryScope::User),
    ] {
        let expected =
            zhuye_memory::resolve_path_with_data_dir(enum_scope, &ws, &data_dir, agent).unwrap();
        let actual = store.path(scope, &ws, agent).unwrap();
        assert_eq!(actual, expected, "{scope} scope 路径与核心不一致");
    }
}

/// 自定义 `ZHUYE_HOME` 时，GUI 记忆路径解析必须指向 `$ZHUYE_HOME/agent-memory/<agent>/MEMORY.md`。
#[test]
fn user_memory_path_honors_zhuye_home() {
    let dir = tempfile::tempdir().unwrap();
    let prev = std::env::var_os("ZHUYE_HOME");
    unsafe {
        std::env::set_var("ZHUYE_HOME", dir.path());
    }
    let ws = PathBuf::from("/tmp/zhuye-memory-home-test");
    let agent_name = crate::workspace::DEFAULT_ACTIVE_AGENT;
    let store = MemoryStore;
    let actual = store.path("user", &ws, agent_name).unwrap();
    let expected = dir
        .path()
        .join("agent-memory")
        .join(agent_name)
        .join("MEMORY.md");
    assert_eq!(actual, expected, "user scope 路径必须跟随 ZHUYE_HOME");
    unsafe {
        match prev {
            Some(v) => std::env::set_var("ZHUYE_HOME", v),
            None => std::env::remove_var("ZHUYE_HOME"),
        }
    }
}
