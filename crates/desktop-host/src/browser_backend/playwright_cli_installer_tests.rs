use super::*;

#[test]
fn syncs_skill_directory_and_writes_zhuye_attach_reference() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg_skill = tmp
        .path()
        .join("managed/node_modules/@playwright/cli/skills/playwright-cli");
    std::fs::create_dir_all(pkg_skill.join("references")).unwrap();
    std::fs::write(
        pkg_skill.join("SKILL.md"),
        "---\nname: playwright-cli\n---\n",
    )
    .unwrap();
    std::fs::write(pkg_skill.join("references/tracing.md"), "# Tracing").unwrap();

    let dest = tmp.path().join("zhuye/skills/playwright-cli");
    sync_skill_from_managed(&tmp.path().join("managed"), &dest).unwrap();
    assert!(dest.join("SKILL.md").is_file());
    assert!(dest.join("references/tracing.md").is_file());
    assert!(dest.join("references/zhuye-cdp-attach.md").is_file());
}

#[test]
fn npm_registry_candidates_include_cn_mirror_fallback() {
    let def = npm_registry_candidates(None);
    assert!(
        def.iter()
            .any(|(_, u)| u.as_deref() == Some(DEFAULT_CN_NPM_REGISTRY))
    );
    let custom = npm_registry_candidates(Some("https://npmmirror.example.com/"));
    assert_eq!(
        custom[0].1.as_deref(),
        Some("https://npmmirror.example.com")
    );
}
