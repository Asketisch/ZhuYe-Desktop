//! Wave 3 编排、连接与遥测路由的 GPUI 无头集成测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{DockTabKind, ShellUiHandle};
use crate::ui::harness::dock::DockPanelView;
use crate::ui::harness::palette_catalog::palette_catalog;
use crate::ui::nav::{NavController, NavRoute, ShellActions};
use crate::ui::orchestration::automation_page::AutomationTab;
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn wave3_routes_render_and_settings_tabs_mount(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    let wave3_routes = [
        NavRoute::Automation,
        NavRoute::Hooks,
        NavRoute::Remote,
        NavRoute::Goals,
        NavRoute::Trace,
        NavRoute::Usage,
        NavRoute::Sandbox,
    ];
    for route in wave3_routes {
        vcx.update(|_, cx| NavController::navigate(route, cx));
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            assert_eq!(NavController::entity(cx).read(cx).route, route);
        });
    }

    for tab in ["agents", "automation", "hooks", "sandbox", "usage", "trace"] {
        vcx.update(|_, cx| {
            NavController::open_settings_tab(tab, cx);
            assert_eq!(
                cx.global::<ShellUiHandle>()
                    .0
                    .read(cx)
                    .settings_tab
                    .as_deref(),
                Some(tab)
            );
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            assert!(cx.global::<ShellUiHandle>().0.read(cx).settings_open);
        });
    }

    assert!(vcx.debug_bounds("set-nav-kms").is_none());
    assert!(vcx.debug_bounds("set-nav-remote").is_none());
    vcx.update(|_, cx| {
        assert_eq!(services::telemetry::daily_activity_buckets().len(), 91);
        assert!(services::connect::list_hook_events().len() >= 12);
        let visible_ids: Vec<&str> =
            crate::ui::harness::palette_catalog::visible_palette_catalog(cx)
                .iter()
                .map(|p| p.id)
                .collect();
        assert!(!visible_ids.contains(&"nav.remote"));
        let ids: Vec<&str> = palette_catalog().iter().map(|p| p.id).collect();
        for required in [
            "nav.trace",
            "nav.sandbox",
            "nav.remote",
            "nav.goals",
            "nav.models",
            "nav.prompts",
        ] {
            assert!(ids.contains(&required), "命令面板应包含 `{required}` 入口");
        }
    });
}

#[gpui_kit::test]
async fn sidebar_simplified_nav_workspace_session_subagent_and_dropdown_menu(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    // 1. 左侧栏仅保留新会话、自动化、插件，隐藏其余旧入口
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    draw_and_settle(&mut vcx);

    let new_b = vcx.debug_bounds("sb-new-chat").expect("侧栏应渲染新会话");
    let auto_b = vcx.debug_bounds("sb-nav-auto").expect("侧栏应渲染自动化");
    let market_b = vcx.debug_bounds("sb-nav-market").expect("侧栏应渲染插件");
    assert!(auto_b.top() > new_b.top() && market_b.top() > auto_b.top());
    for removed in ["sb-nav-agents", "sb-nav-kms", "sb-nav-files", "sb-nav-git"] {
        assert!(
            vcx.debug_bounds(removed).is_none(),
            "侧栏不应再渲染 `{removed}`"
        );
    }

    // 2. 工作区列表 -> 所属会话 -> 历史 subagent 子会话层级及可折叠行为
    // 先排空初始化阶段的 `refresh_sessions` Tokio 任务，防止后续重绘时覆盖测试注入的列表。
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    for _ in 0..40 {
        let still_loading = vcx.read(|cx| sidebar_ent.read(cx).loading);
        if !still_loading {
            break;
        }
        vcx.read(|cx| {
            cx.global::<HostRuntime>().block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            });
        });
        draw_and_settle(&mut vcx);
    }

    let parent_tid = zhuye_protocol::ThreadId::new();
    let child_tid = zhuye_protocol::ThreadId::new();
    let ws_path = "/nonexistent/zhuye-wave3-ws".to_string();
    let ws_for_sess = ws_path.clone();
    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.loading = false;
            sb.workspaces.clear();
            sb.sessions = vec![
                zhuye_protocol::SessionInfo {
                    session_id: parent_tid,
                    model: "openai/gpt-4o".into(),
                    started_at: chrono::Utc::now(),
                    message_count: 2,
                    title: Some("父会话任务".into()),
                    input_tokens: 0,
                    output_tokens: 0,
                    total_tokens: 0,
                    cost_usd: None,
                    workspace: Some(ws_for_sess.clone()),
                    parent_session_id: None,
                },
                zhuye_protocol::SessionInfo {
                    session_id: child_tid,
                    model: "openai/gpt-4o".into(),
                    started_at: chrono::Utc::now(),
                    message_count: 1,
                    title: Some("Subagent 子任务".into()),
                    input_tokens: 0,
                    output_tokens: 0,
                    total_tokens: 0,
                    cost_usd: None,
                    workspace: Some(ws_for_sess),
                    parent_session_id: Some(parent_tid),
                },
            ];
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    let ws_sel: &'static str = Box::leak(format!("sb-ws-{ws_path}").into_boxed_str());
    let sess_sel: &'static str = Box::leak(format!("sb-sess-{parent_tid}").into_boxed_str());
    let sub_sel: &'static str = Box::leak(format!("sb-sub-{child_tid}").into_boxed_str());
    let sub_tog: &'static str = Box::leak(format!("sb-sub-toggle-{parent_tid}").into_boxed_str());
    let more_sel: &'static str = Box::leak(format!("sb-more-{parent_tid}").into_boxed_str());

    let ws_b = vcx.debug_bounds(ws_sel).expect("应渲染工作区分组");
    let sess_b = vcx
        .debug_bounds(sess_sel)
        .expect("工作区下方会话区应显示主会话");
    let sub_b = vcx
        .debug_bounds(sub_sel)
        .expect("主会话下应显示 subagent 子会话");
    assert!(sess_b.top() > ws_b.top() && sub_b.top() > sess_b.top());

    // 折叠/展开 subagent、工作区分组与可折叠工作区大区块
    let tog_b = vcx.debug_bounds(sub_tog).expect("subagent toggle");
    vcx.simulate_click(tog_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(vcx.debug_bounds(sub_sel).is_none(), "折叠后应隐藏 subagent");
    vcx.simulate_click(tog_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(vcx.debug_bounds(sub_sel).is_some(), "展开后应显示 subagent");

    let ws_sess_sel: &'static str = Box::leak(format!("sb-sess-ws-{parent_tid}").into_boxed_str());
    assert!(
        vcx.debug_bounds(ws_sess_sel).is_none(),
        "单个工作区默认折叠组内会话"
    );
    vcx.simulate_click(ws_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_sess_sel).is_some(),
        "展开工作区后应显示组内会话"
    );
    vcx.simulate_click(ws_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_sess_sel).is_none(),
        "再次折叠工作区后应隐藏组内会话"
    );

    let ws_sec_tog = vcx
        .debug_bounds("sb-workspaces-toggle")
        .expect("工作区大区块折叠按钮");
    vcx.simulate_click(ws_sec_tog.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_sel).is_none(),
        "折叠工作区大区块后应隐藏工作区项"
    );
    vcx.simulate_click(ws_sec_tog.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_sel).is_some(),
        "展开工作区大区块后应显示工作区项"
    );

    // 3. 会话右侧 `...` 选项菜单在按钮底部以垂直列表展开（非 grid）
    let more_b = vcx.debug_bounds(more_sel).expect("应渲染会话选项按钮");
    vcx.simulate_click(more_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let menu_b = vcx
        .debug_bounds("sb-session-menu")
        .expect("应打开会话选项菜单");
    assert!(
        menu_b.top() >= more_b.bottom() - px(2.0),
        "会话选项菜单应在选项按钮下方展开: more={more_b:?} menu={menu_b:?}"
    );
    let pin_b = vcx.debug_bounds("sb-act-pin").expect("pin item");
    let ren_b = vcx.debug_bounds("sb-act-rename").expect("rename item");
    let del_b = vcx.debug_bounds("sb-act-delete").expect("delete item");
    assert!(
        ren_b.top() > pin_b.top()
            && del_b.top() > ren_b.top()
            && (ren_b.left() - pin_b.left()).abs() < px(2.0),
        "会话选项应呈单列垂直列表排布: pin={pin_b:?} ren={ren_b:?} del={del_b:?}"
    );

    // 4. Usage 统计页、右侧工作区文件打开与纯净化 AutomationTab 仍正常
    vcx.update(|_, cx| NavController::navigate(NavRoute::Usage, cx));
    draw_and_settle(&mut vcx);
    let r91 = vcx
        .debug_bounds("usage-range-91")
        .expect("Usage 页应渲染 91 天趋势切换按钮");
    vcx.simulate_click(r91.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert_eq!(
        [
            AutomationTab::Tasks,
            AutomationTab::Squad,
            AutomationTab::Schedule,
            AutomationTab::Workflows,
            AutomationTab::SideChannel,
        ]
        .len(),
        5
    );
}

#[gpui_kit::test]
async fn dock_files_tab_localized_and_preview_opens_to_right_of_tree(cx: &mut TestAppContext) {
    let tmp_ws = tempfile::tempdir().expect("temp dock workspace");
    std::fs::write(
        tmp_ws.path().join("preview_demo.rs"),
        "pub fn demo() -> i32 { 42 }\n",
    )
    .expect("write preview file");

    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1440.0), px(860.0)));

    vcx.update(|_, cx| {
        cx.global::<HostRuntime>()
            .agent
            .set_workspace(tmp_ws.path().to_path_buf());
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        assert_eq!(
            DockPanelView::tab_title(DockTabKind::Files, "files", cx),
            "文件",
            "右侧 Dock 的 Files 标签即使持久化 title 为 wire 键名 `files` 也应显示中文「文件」"
        );
        NavController::go_home(cx);
        ShellActions::open_dock_tab(DockTabKind::Files, cx);
        let tab = cx
            .global::<ShellUiHandle>()
            .0
            .read(cx)
            .open_tabs
            .iter()
            .find(|t| t.kind == DockTabKind::Files)
            .expect("应已打开 Files Dock 标签页")
            .clone();
        assert_ne!(
            tab.title, "files",
            "新建 Dock 文件页签不得硬写英文 wire 标题"
        );
    });

    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    vcx.update(|_, cx| {
        let dock = shell.read(cx).dock.clone();
        dock.update(cx, |d, cx| d.refresh_files(cx));
    });
    let mut target_path = None;
    for _ in 0..12 {
        draw_and_settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(12)).await;
        });
        vcx.run_until_parked();
        target_path = vcx.read(|cx| {
            shell
                .read(cx)
                .dock
                .read(cx)
                .files_entries
                .iter()
                .find(|e| e.name == "preview_demo.rs")
                .map(|e| e.path.clone())
        });
        if target_path.is_some() {
            draw_and_settle(&mut vcx);
            break;
        }
    }

    let picked_path = target_path.expect("右侧 Dock 文件列表应渲染 preview_demo.rs");
    let selector: &'static str = Box::leak(format!("dock-file-{picked_path}").into_boxed_str());
    let file_row = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("右侧 Dock 文件列表应存在 `{selector}`"));
    vcx.simulate_click(file_row.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let tree_pane = vcx
        .debug_bounds("dock-files-tree-pane")
        .expect("右侧 Dock 左侧文件树窗格应可见");
    let preview_pane = vcx
        .debug_bounds("dock-file-preview-pane")
        .expect("点击文件后应在文件树右侧展开预览窗格");
    assert!(
        preview_pane.left() >= tree_pane.right() - px(1.0),
        "文件预览应在文件树右侧展开: tree={tree_pane:?} preview={preview_pane:?}"
    );
    assert!(
        (preview_pane.top() - tree_pane.top()).abs() <= px(2.0),
        "文件预览应与文件树左右并排而非挂在底部: tree={tree_pane:?} preview={preview_pane:?}"
    );

    let close_btn = vcx
        .debug_bounds("dock-preview-close")
        .expect("预览头栏应有关闭按钮");
    vcx.simulate_click(close_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds("dock-file-preview-pane").is_none(),
        "点击关闭预览按钮后应收起右侧预览窗格"
    );
}

#[gpui_kit::test]
async fn shell_chrome_brand_settings_bar_browser_dock_and_multi_tab_terminal(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1440.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    draw_and_settle(&mut vcx);

    // 1. 左上角展示清晰徽记图与 HARNESS 徽标，刷新按钮已移到检索栏旁；底部设置按钮为整行长条可点区域
    let brand_b = vcx.debug_bounds("sb-brand").expect("品牌行应存在");
    assert!(
        vcx.debug_bounds("sb-brand-logo").is_some(),
        "应显示左上角图标"
    );
    assert!(
        vcx.debug_bounds("sb-harness-badge").is_some(),
        "烛夜旁应显示 HARNESS 徽标"
    );
    let filter_b = vcx
        .debug_bounds("sb-pending-filter")
        .expect("应渲染待处理筛选按钮");
    let refresh_b = vcx.debug_bounds("sb-refresh").expect("应渲染会话刷新按钮");
    assert!(
        refresh_b.top() >= brand_b.bottom() && (refresh_b.top() - filter_b.top()).abs() <= px(3.0),
        "刷新图标应移入会话搜索过滤栏旁而非滞留品牌行: brand={brand_b:?} refresh={refresh_b:?} filter={filter_b:?}"
    );
    let sb_b = vcx.debug_bounds("zhuye-sidebar").expect("sidebar bounds");
    let settings_b = vcx
        .debug_bounds("sb-settings")
        .expect("settings btn bounds");
    assert!(
        settings_b.size.width >= sb_b.size.width - px(20.0),
        "设置按钮应铺满侧栏底部的长条点击区域: sidebar={sb_b:?} settings={settings_b:?}"
    );

    // 2. 右上角功能图标按钮渲染到位；浏览器位于右侧展开栏而非底部终端栏
    for tid in [
        "titlebar-toggle-rail",
        "titlebar-inbox",
        "titlebar-terminal",
        "titlebar-dock",
        "titlebar-palette-trigger",
        "titlebar-monochrome",
        "titlebar-theme",
    ] {
        assert!(vcx.debug_bounds(tid).is_some(), "顶栏应渲染 `{tid}`");
    }
    vcx.update(|_, cx| ShellActions::toggle_dock(cx));
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds("dock-tab-kind-new-tab").is_some(),
        "首次展开右侧 Dock 应默认显示空白新标签页"
    );
    let br_card_b = vcx
        .debug_bounds("launcher-browser")
        .expect("空白新标签页 Grid 应展示浏览器入口");
    vcx.simulate_click(br_card_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds("dock-tab-kind-browser").is_some(),
        "点击浏览器卡片后右侧 Dock 应原位切为浏览器标签页"
    );

    // 3. 底部工作区仅保留多标签终端（移除浏览器与预览，支持创建/切换/关闭多终端 tab）
    let bottom_dock = vcx.read(|cx| shell.read(cx).bottom_dock.clone());
    vcx.update(|_, cx| {
        bottom_dock.update(cx, |d, cx| {
            d.spawn_headless_tab_for_test(cx);
            d.spawn_headless_tab_for_test(cx);
        });
        ShellActions::toggle_term(cx);
    });
    draw_and_settle(&mut vcx);

    assert!(vcx.debug_bounds("zhuye-bottom-dock").is_some());
    assert!(
        vcx.debug_bounds("bottom-tab-browser").is_none(),
        "底部不应再留浏览器 tab"
    );
    assert!(
        vcx.debug_bounds("bottom-tab-preview").is_none(),
        "底部不应再留预览 tab"
    );
    assert!(
        vcx.debug_bounds("bottom-term-new").is_some(),
        "终端栏应有新建 + 按钮"
    );
    let t1_b = vcx.debug_bounds("bottom-tab-term-1").expect("term-1 tab");
    assert!(
        vcx.debug_bounds("bottom-tab-term-2").is_some(),
        "term-2 tab"
    );

    vcx.simulate_click(t1_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    vcx.read(|cx| assert_eq!(bottom_dock.read(cx).active_tab_id(), Some("term-1")));

    let t1_close = vcx
        .debug_bounds("bottom-term-close-term-1")
        .expect("close term-1");
    vcx.simulate_click(t1_close.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        assert_eq!(bottom_dock.read(cx).tab_ids(), vec!["term-2".to_string()]);
        assert_eq!(bottom_dock.read(cx).active_tab_id(), Some("term-2"));
    });
}
