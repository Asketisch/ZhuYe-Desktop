//! 侧栏工作区分组操作、下拉菜单（Worktrees / 编辑 / 置顶 / 删除 / 管理项目）与 5 条折叠测试。

use gpui_kit::{Modifiers, VisualTestContext, px};
use zhuye_protocol::{SessionInfo, ThreadId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::PreferencesStore;
use crate::ui::harness::sidebar_ws::WS_SESSION_FOLD_LIMIT;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn make_session(title: &str, ws: &str) -> SessionInfo {
    SessionInfo {
        session_id: ThreadId::new(),
        model: "openai/gpt-4o".into(),
        started_at: chrono::Utc::now(),
        message_count: 1,
        title: Some(title.into()),
        input_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost_usd: None,
        workspace: Some(ws.into()),
        parent_session_id: None,
    }
}

#[gpui_kit::test]
async fn sidebar_workspace_controls_menu_and_five_session_fold(cx: &mut gpui_kit::TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    // 先排空初始化阶段的 `refresh_sessions` Tokio 任务，防止后续 pump Tokio 时覆盖测试注入的列表。
    for _ in 0..4 {
        vcx.read(|cx| {
            let _ = cx
                .global::<HostRuntime>()
                .tokio
                .block_on(tokio::task::yield_now());
        });
        draw_and_settle(&mut vcx);
    }

    // 不存在的合成路径可避免 `set_workspace` 验证通过后改写本机真实 `~/.zhuye/workspaces.json`。
    let ws_a = "/nonexistent/zhuye-ws-alpha".to_string();
    let ws_b = "/nonexistent/zhuye-ws-beta".to_string();

    let mut sessions_a = Vec::new();
    for i in 0..7 {
        sessions_a.push(make_session(&format!("Alpha 会话 {i}"), &ws_a));
    }
    let sess_b0 = make_session("Beta 会话 0", &ws_b);
    let sess_b1 = make_session("Beta 会话 1", &ws_b);

    let mut all_sessions = sessions_a.clone();
    all_sessions.push(sess_b0);
    all_sessions.push(sess_b1);

    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.loading = false;
            sb.workspaces.clear();
            sb.sessions = all_sessions;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    // 1. 超过 5 条会话默认折叠，仅展示前 5 条与「显示更多」
    for (idx, sess) in sessions_a.iter().enumerate() {
        let sel: &'static str = Box::leak(format!("sb-sess-{}", sess.session_id).into_boxed_str());
        if idx < WS_SESSION_FOLD_LIMIT {
            assert!(
                vcx.debug_bounds(sel).is_some(),
                "前 {WS_SESSION_FOLD_LIMIT} 条会话应默认可见: idx={idx}"
            );
        } else {
            assert!(
                vcx.debug_bounds(sel).is_none(),
                "第 6 条起应默认折叠隐藏: idx={idx}"
            );
        }
    }
    let show_more_a: &'static str = Box::leak(format!("sb-ws-show-more-{ws_a}").into_boxed_str());
    let show_more_b: &'static str = Box::leak(format!("sb-ws-show-more-{ws_b}").into_boxed_str());
    let sm_b = vcx
        .debug_bounds(show_more_a)
        .expect("超过 5 条会话的工作区应渲染「显示更多」");
    assert!(
        vcx.debug_bounds(show_more_b).is_none(),
        "不足 5 条的工作区不应渲染「显示更多」"
    );

    // 点击「显示更多」展开全部，再点「收起」重新折叠
    vcx.simulate_click(sm_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let sess6_sel: &'static str =
        Box::leak(format!("sb-sess-{}", sessions_a[6].session_id).into_boxed_str());
    assert!(
        vcx.debug_bounds(sess6_sel).is_some(),
        "展开后第 7 条会话应可见"
    );
    let collapse_b = vcx.debug_bounds(show_more_a).expect("收起按钮");
    vcx.simulate_click(collapse_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(sess6_sel).is_none(),
        "收起后第 7 条会话应重新隐藏"
    );

    // 2. 工作区右侧 `+` 与 `⋯` 操作按钮 + 下拉菜单五项垂直排列
    let new_a: &'static str = Box::leak(format!("sb-ws-new-{ws_a}").into_boxed_str());
    let new_b: &'static str = Box::leak(format!("sb-ws-new-{ws_b}").into_boxed_str());
    let more_b_sel: &'static str = Box::leak(format!("sb-ws-more-{ws_b}").into_boxed_str());
    assert!(vcx.debug_bounds(new_a).is_some(), "应存在 `+` 新建会话按钮");
    assert!(vcx.debug_bounds(new_b).is_some(), "Beta 应存在 `+` 按钮");
    let more_b = vcx
        .debug_bounds(more_b_sel)
        .expect("工作区右侧应存在 `⋯` 更多操作按钮");

    vcx.simulate_click(more_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let menu_b = vcx
        .debug_bounds("sb-ws-menu")
        .expect("点击 `⋯` 后应打开工作区下拉菜单");
    assert!(
        menu_b.top() >= more_b.bottom() - px(2.0),
        "菜单应位于按钮下方: more={more_b:?} menu={menu_b:?}"
    );
    let wt_i = vcx
        .debug_bounds("sb-ws-act-worktrees")
        .expect("Worktrees 项");
    let edit_i = vcx.debug_bounds("sb-ws-act-edit").expect("编辑项目项");
    let pin_i = vcx.debug_bounds("sb-ws-act-pin").expect("置顶项");
    let del_i = vcx.debug_bounds("sb-ws-act-delete").expect("删除项目项");
    let mgr_i = vcx.debug_bounds("sb-ws-act-manage").expect("管理项目项");
    assert!(
        wt_i.top() < edit_i.top()
            && edit_i.top() < pin_i.top()
            && pin_i.top() < del_i.top()
            && del_i.top() < mgr_i.top(),
        "工作区菜单 5 项应垂直依次排列"
    );

    // 3. 置顶工作区：Beta 置顶后排到 Alpha 上方
    vcx.simulate_click(pin_i.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let ws_a_hdr: &'static str = Box::leak(format!("sb-ws-{ws_a}").into_boxed_str());
    let ws_b_hdr: &'static str = Box::leak(format!("sb-ws-{ws_b}").into_boxed_str());
    let a_b = vcx.debug_bounds(ws_a_hdr).expect("Alpha 分组头");
    let b_b = vcx.debug_bounds(ws_b_hdr).expect("Beta 分组头");
    assert!(b_b.top() < a_b.top(), "置顶后 Beta 工作区应排在 Alpha 上方");
    assert!(vcx.read(|cx| {
        cx.global::<PreferencesStore>()
            .snapshot()
            .pinned_workspaces
            .contains(&ws_b)
    }));

    // 4. 编辑项目名并保存别名
    let more_b2 = vcx.debug_bounds(more_b_sel).expect("Beta 更多按钮");
    vcx.simulate_click(more_b2.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let edit_btn = vcx.debug_bounds("sb-ws-act-edit").expect("编辑项目项");
    vcx.simulate_click(edit_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        assert_eq!(
            sidebar_ent.read(cx).rename_workspace_path.as_deref(),
            Some(ws_b.as_str())
        );
    });
    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.commit_rename_workspace(ws_b.clone(), "重构项目别名".into(), cx);
        });
    });
    draw_and_settle(&mut vcx);
    assert!(vcx.debug_bounds(ws_b_hdr).is_some());
    vcx.read(|cx| {
        assert_eq!(
            cx.global::<PreferencesStore>()
                .snapshot()
                .workspace_aliases
                .get(&ws_b)
                .map(String::as_str),
            Some("重构项目别名")
        );
    });

    // 5. Worktrees 菜单项：切换至 Git -> Worktrees 标签页
    let more_b3 = vcx.debug_bounds(more_b_sel).expect("Beta 更多按钮");
    vcx.simulate_click(more_b3.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let wt_btn = vcx
        .debug_bounds("sb-ws-act-worktrees")
        .expect("Worktrees 项");
    vcx.simulate_click(wt_btn.center(), Modifiers::default());
    vcx.read(|cx| {
        let _ = cx
            .global::<HostRuntime>()
            .tokio
            .block_on(async { tokio::task::yield_now().await });
    });
    draw_and_settle(&mut vcx);
    vcx.update(|_, cx| {
        assert_eq!(NavController::entity(cx).read(cx).route, NavRoute::Git);
    });
    assert!(
        vcx.debug_bounds("git-tab-wt").is_some(),
        "应渲染 Git 页面与 Worktrees 标签"
    );

    // 6. 删除项目：从侧栏隐藏并清理该工作区偏好
    let more_b4 = vcx.debug_bounds(more_b_sel).expect("Beta 更多按钮");
    vcx.simulate_click(more_b4.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let del_btn = vcx.debug_bounds("sb-ws-act-delete").expect("删除项目项");
    vcx.simulate_click(del_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_b_hdr).is_none(),
        "删除项目后侧栏应不再展示 Beta 分组"
    );
    vcx.read(|cx| {
        let prefs = cx.global::<PreferencesStore>().snapshot();
        assert!(!prefs.pinned_workspaces.contains(&ws_b));
        assert!(!prefs.workspace_aliases.contains_key(&ws_b));
    });
}
