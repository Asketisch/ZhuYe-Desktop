//! 右侧栏默认空白「新标签页」、双列响应式 Grid 启动器、原位替换及搜索/URL 直达无头 GPUI 回归测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{DockTabKind, ShellUiHandle};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn default_dock_opens_empty_new_tab_with_responsive_two_column_grid(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(!su.dock_open);
        assert!(su.open_tabs.is_empty(), "首次启动右侧栏不得预开任何页签");
    });

    // 点击顶栏右侧栏开关后，仅打开空白「新标签页」
    let dock_btn = vcx.debug_bounds("titlebar-dock").expect("titlebar-dock");
    vcx.simulate_click(dock_btn.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(su.dock_open);
        assert_eq!(su.open_tabs.len(), 1);
        assert_eq!(su.open_tabs[0].kind, DockTabKind::NewTab);
    });
    assert!(vcx.debug_bounds("dock-tab-kind-new-tab").is_some());
    assert!(vcx.debug_bounds("dock-launcher-search").is_some());

    // 默认 440px 宽度下 7 张卡片按 2 列排布，不再包含冗余终端卡片。
    let c_insp = vcx
        .debug_bounds("launcher-inspector")
        .expect("launcher-inspector");
    let c_files = vcx.debug_bounds("launcher-files").expect("launcher-files");
    let c_browser = vcx
        .debug_bounds("launcher-browser")
        .expect("launcher-browser");
    let c_plan = vcx.debug_bounds("launcher-plan").expect("launcher-plan");
    for id in [
        "launcher-review",
        "launcher-agents",
        "launcher-leaderboards",
    ] {
        assert!(vcx.debug_bounds(id).is_some(), "启动器应渲染 `{id}`");
    }
    assert!(
        vcx.debug_bounds("launcher-terminal").is_none(),
        "右侧展开启动器不应再渲染终端入口（右上角标题栏已有快捷按钮）"
    );
    assert!(
        (c_insp.top() - c_files.top()).abs() <= px(2.0) && c_files.left() >= c_insp.right(),
        "440px 下检查器与文件卡片应呈左右双列同行: insp={c_insp:?}, files={c_files:?}"
    );
    assert!(
        c_browser.top() >= c_insp.bottom() && c_plan.top() > c_browser.top(),
        "440px 下浏览器与计划卡片应依次换行排布"
    );

    // 窄化右栏到 320px (< 380px) 时自动退化为 1 列，避免卡片文本挤碎
    vcx.update(|_, cx| {
        ShellActions::update_with_prefs(cx, |s, _, cx| {
            s.set_dock_width_transient(320, cx);
        });
    });
    settle(&mut vcx);
    let c_insp_narrow = vcx.debug_bounds("launcher-inspector").unwrap();
    let c_files_narrow = vcx.debug_bounds("launcher-files").unwrap();
    assert!(
        c_files_narrow.top() >= c_insp_narrow.bottom(),
        "窄于 380px 时应自动退化为单列排布: insp={c_insp_narrow:?}, files={c_files_narrow:?}"
    );
}

#[gpui_kit::test]
async fn launcher_replaces_new_tab_in_place_and_terminal_opens_bottom_dock(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        ShellActions::toggle_dock(cx);
    });
    settle(&mut vcx);

    // 1) 右侧启动器不含终端卡片，点击右上角「终端」快捷按钮应展开底部终端面板（不破坏当前右侧栏空白新标签页）
    assert!(vcx.debug_bounds("launcher-terminal").is_none());
    let term_btn = vcx
        .debug_bounds("titlebar-terminal")
        .expect("titlebar-terminal");
    vcx.simulate_click(term_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("zhuye-bottom-dock").is_some(),
        "点击右上角标题栏终端入口后应展开底部终端"
    );
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(su.term_open);
        assert_eq!(su.open_tabs.len(), 1);
        assert_eq!(su.open_tabs[0].kind, DockTabKind::NewTab);
    });

    // 2) 选择「检查器」应原位替换当前新标签页
    let insp_card = vcx.debug_bounds("launcher-inspector").unwrap();
    vcx.simulate_click(insp_card.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert_eq!(su.open_tabs.len(), 1);
        assert_eq!(su.open_tabs[0].kind, DockTabKind::Inspector);
        assert_eq!(su.active_tab_id, "tab-inspector");
    });

    // 3) 点击 `+` 新开空白页后选择「审查」应原位替换在第二位；再新开空白页选择已打开的「检查器」应关闭空白页并聚焦检查器
    let add_btn = vcx.debug_bounds("dock-new-tab").expect("dock-new-tab");
    vcx.simulate_click(add_btn.center(), Modifiers::default());
    settle(&mut vcx);
    let rev_card = vcx.debug_bounds("launcher-review").unwrap();
    vcx.simulate_click(rev_card.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.read(|cx| {
        let kinds: Vec<DockTabKind> = cx
            .global::<ShellUiHandle>()
            .0
            .read(cx)
            .open_tabs
            .iter()
            .map(|t| t.kind)
            .collect();
        assert_eq!(kinds, vec![DockTabKind::Inspector, DockTabKind::Review]);
    });

    let add_btn2 = vcx.debug_bounds("dock-new-tab").unwrap();
    vcx.simulate_click(add_btn2.center(), Modifiers::default());
    settle(&mut vcx);
    let insp_card2 = vcx.debug_bounds("launcher-inspector").unwrap();
    vcx.simulate_click(insp_card2.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        let kinds: Vec<DockTabKind> = su.open_tabs.iter().map(|t| t.kind).collect();
        assert_eq!(kinds, vec![DockTabKind::Inspector, DockTabKind::Review]);
        assert_eq!(su.active_tab_id, "tab-inspector");
    });

    // 4) 关闭「新标签页」不得写入 closed_tabs（不会出现恢复空白页的撤销按钮）
    vcx.update(|_, cx| ShellActions::open_dock_tab(DockTabKind::NewTab, cx));
    settle(&mut vcx);
    let close_new = vcx
        .debug_bounds("dock-tab-close-tab-new-tab")
        .expect("close new tab");
    vcx.simulate_click(close_new.center(), Modifiers::default());
    settle(&mut vcx);
    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(su.closed_tabs.is_empty(), "关闭空白新标签页不得污染历史");
    });
    assert!(vcx.debug_bounds("dock-reopen").is_none());
}

#[gpui_kit::test]
async fn launcher_search_opens_workspace_file_preview_and_url_in_browser(cx: &mut TestAppContext) {
    let tmp_ws = tempfile::tempdir().expect("temp workspace");
    let src_dir = tmp_ws.path().join("src");
    std::fs::create_dir_all(&src_dir).expect("mkdir src");
    std::fs::write(
        src_dir.join("demo_target.rs"),
        "pub fn hello() -> i32 { 7 }\n",
    )
    .expect("write demo_target.rs");

    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));

    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    vcx.update(|_, cx| {
        cx.global::<HostRuntime>()
            .agent
            .set_workspace(tmp_ws.path().to_path_buf());
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        let dock = shell.read(cx).dock.clone();
        dock.update(cx, |d, cx| d.refresh_files(cx));
        ShellActions::toggle_dock(cx);
    });
    for _ in 0..15 {
        settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        vcx.run_until_parked();
        let ready = vcx.read(|cx| {
            shell
                .read(cx)
                .dock
                .read(cx)
                .files_entries
                .iter()
                .any(|e| e.name == "demo_target.rs")
        });
        if ready {
            break;
        }
    }

    let launcher = vcx.read(|cx| shell.read(cx).dock.read(cx).launcher.clone());
    vcx.update(|window, cx| {
        launcher.update(cx, |l, cx| {
            l.set_search_query_for_test("demo_target", window, cx)
        });
    });
    settle(&mut vcx);

    let file_hit = vcx
        .debug_bounds("launcher-hit-file-0")
        .expect("搜索应命中工作区文件 demo_target.rs");
    vcx.simulate_click(file_hit.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        let active = su
            .open_tabs
            .iter()
            .find(|t| t.id == su.active_tab_id)
            .expect("应存在激活的文件页签");
        assert_eq!(active.kind, DockTabKind::Files);
    });
    assert!(
        vcx.debug_bounds("dock-file-preview-pane").is_some(),
        "点击搜索命中的文件后应打开文件标签页并直接展开右侧代码预览"
    );

    // 切回新标签页并输入本地开发地址，应出现「在浏览器中打开」入口并可直达浏览器页签
    vcx.update(|window, cx| {
        ShellActions::open_dock_tab(DockTabKind::NewTab, cx);
        launcher.update(cx, |l, cx| {
            l.set_search_query_for_test("localhost:3000", window, cx)
        });
    });
    settle(&mut vcx);

    let url_hit = vcx
        .debug_bounds("launcher-hit-url")
        .expect("输入 localhost:3000 应呈现浏览器直达入口");
    vcx.simulate_click(url_hit.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert_eq!(su.active_tab_id, "tab-browser");
    });
    assert!(vcx.debug_bounds("dock-tab-kind-browser").is_some());
    assert!(vcx.debug_bounds("zhuye-browser-panel").is_some());
}

#[gpui_kit::test]
async fn unassigned_workspace_keeps_files_empty_and_changes_default_collapsed(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());

    // 1) 空白会话（无工作区）时，Files 页签与启动器文件检索均须保持为空，不得扫描兜底目录
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::clear_workspace_new_chat(cx);
        ShellActions::open_dock_tab(DockTabKind::Files, cx);
    });
    settle(&mut vcx);
    host.block_on(async {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    });
    settle(&mut vcx);

    vcx.read(|cx| {
        let dock = shell.read(cx).dock.read(cx);
        assert!(dock.files_root.is_empty());
        assert!(dock.files_entries.is_empty(), "空白会话右侧 Files 必须为空");
    });
    let launcher = vcx.read(|cx| shell.read(cx).dock.read(cx).launcher.clone());
    vcx.update(|window, cx| {
        ShellActions::open_dock_tab(DockTabKind::NewTab, cx);
        launcher.update(cx, |l, cx| l.set_search_query_for_test("Cargo", window, cx));
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("launcher-hit-file-0").is_none());

    // 2) 打开真实 Git 仓库后，审查区与检查器变更文件均须默认折叠
    let repo = tempfile::tempdir().expect("temp git repo");
    let run_git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .current_dir(repo.path())
            .args(args)
            .status()
            .expect("git")
            .success();
        assert!(ok, "git {args:?} failed");
    };
    run_git(&["init", "-q"]);
    run_git(&["config", "user.name", "test"]);
    run_git(&["config", "user.email", "test@example.com"]);
    std::fs::write(repo.path().join("a.rs"), "fn a() {}\n").unwrap();
    run_git(&["add", "a.rs"]);
    run_git(&["commit", "-q", "-m", "init"]);
    std::fs::write(repo.path().join("a.rs"), "fn a() {\n    let x = 1;\n}\n").unwrap();
    std::fs::write(repo.path().join("b.rs"), "pub fn b() {}\n").unwrap();

    vcx.update(|_, cx| {
        NavController::open_workspace_new_chat(
            repo.path().to_string_lossy().into_owned(),
            None,
            cx,
        );
        ShellActions::open_dock_tab(DockTabKind::Review, cx);
    });
    for _ in 0..20 {
        settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        vcx.run_until_parked();
        if vcx.debug_bounds("diff-file-hdr-0").is_some() {
            break;
        }
    }
    assert!(vcx.debug_bounds("diff-file-hdr-0").is_some());
    assert!(vcx.debug_bounds("diff-file-hdr-1").is_some());
    vcx.read(|cx| {
        let dv = shell
            .read(cx)
            .dock
            .read(cx)
            .review_diff
            .as_ref()
            .expect("review diff viewer")
            .read(cx);
        assert_eq!(dv.file_count(cx), 2);
        assert!(!dv.is_file_expanded("a.rs"));
        assert!(!dv.is_file_expanded("b.rs"));
    });

    vcx.update(|_, cx| {
        ShellActions::set_inspector_tab(crate::stores::InspectorTab::Changes, cx);
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
        let insp = shell.read(cx).dock.read(cx).inspector.clone();
        insp.update(cx, |i, cx| i.refresh_git(cx));
    });
    for _ in 0..20 {
        settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        vcx.run_until_parked();
        if vcx.debug_bounds("insp-chg-row-0").is_some() {
            break;
        }
    }
    assert!(vcx.debug_bounds("insp-chg-row-0").is_some());
    assert!(vcx.debug_bounds("insp-chg-row-1").is_some());
    vcx.read(|cx| {
        let insp = shell.read(cx).dock.read(cx).inspector.read(cx);
        assert!(
            insp.expanded_git_files.is_empty(),
            "检查器 Git 变更列表应默认全部折叠"
        );
    });
}
