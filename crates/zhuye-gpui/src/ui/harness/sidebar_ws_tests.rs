//! 侧栏工作区分组操作、下拉菜单（Worktrees / 编辑 / 置顶 / 删除 / 管理项目）与 5 条折叠测试。

use gpui_kit::{Modifiers, VisualTestContext, px};
use zhuye_protocol::event_msg::EventMsg;
use zhuye_protocol::{SessionInfo, ThreadId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{AgentStoreHandle, PreferencesStore};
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

fn make_session(title: &str, ws: &str, age_secs: i64) -> SessionInfo {
    SessionInfo {
        session_id: ThreadId::new(),
        model: "openai/gpt-4o".into(),
        started_at: chrono::Utc::now() - chrono::Duration::seconds(age_secs),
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
    // 侧栏会把进程级 `WorkspaceState` 的当前工作区渲染为首个分组头，并发测试切换工作区时
    // 其下全部行整体移位，按上一帧坐标的点击会落到相邻行：持锁与所有工作区改动方串行化。
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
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
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    // 排空初始化阶段的 `refresh_sessions` Tokio 任务，防止后续 pump Tokio 时覆盖测试注入的列表。
    for _ in 0..200 {
        if !vcx.read(|cx| sidebar_ent.read(cx).loading) {
            break;
        }
        vcx.read(|cx| {
            cx.global::<HostRuntime>().tokio.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            });
        });
        draw_and_settle(&mut vcx);
    }

    // 不存在的合成路径可避免 `set_workspace` 验证通过后改写本机真实 `~/.zhuye/workspaces.json`。
    let ws_a = "/nonexistent/zhuye-ws-alpha".to_string();
    let ws_b = "/nonexistent/zhuye-ws-beta".to_string();

    let mut sessions_a = Vec::new();
    for i in 0..7 {
        sessions_a.push(make_session(&format!("Alpha 会话 {i}"), &ws_a, i as i64));
    }
    let sess_b0 = make_session("Beta 会话 0", &ws_b, 20);
    let beta0_id = sess_b0.session_id;
    let sess_b1 = make_session("Beta 会话 1", &ws_b, 21);
    let mut sess_unassigned = make_session("无工作区独立会话", "", 30);
    sess_unassigned.workspace = None;
    let unassigned_id = sess_unassigned.session_id;

    let mut all_sessions = sessions_a.clone();
    all_sessions.push(sess_b0);
    all_sessions.push(sess_b1);
    all_sessions.push(sess_unassigned);

    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.refresh_seq = sb.refresh_seq.wrapping_add(1);
            sb.loading = false;
            sb.workspaces.clear();
            sb.sessions = all_sessions;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    // 0. 顶部应渲染「工作区」头（含折叠切换、批量展开与 `+` 添加工作区入口），其下才是「会话」区（含 `+` 无工作区会话入口）
    let ws_sec_hdr = vcx
        .debug_bounds("sb-workspaces-header")
        .expect("工作区区头应存在");
    let ws_add_btn = vcx
        .debug_bounds("sb-ws-add")
        .expect("工作区上方应存在 `+` 添加工作区按钮");
    let ws_toggle_all = vcx
        .debug_bounds("sb-ws-toggle-all")
        .expect("应存在工作区展开/折叠全部按钮");
    let sess_sec_hdr = vcx
        .debug_bounds("sb-sessions-header")
        .expect("工作区下方应存在会话总览区头");
    let new_unassigned_btn = vcx
        .debug_bounds("sb-new-unassigned-chat")
        .expect("会话区头应存在创建无工作区会话按钮");
    assert!(ws_add_btn.top() <= ws_sec_hdr.bottom() + px(2.0));
    assert!(ws_toggle_all.top() <= ws_sec_hdr.bottom() + px(2.0));
    assert!(
        sess_sec_hdr.top() > ws_sec_hdr.bottom(),
        "会话总览区必须位于工作区列表下方"
    );
    assert!(new_unassigned_btn.center().y >= sess_sec_hdr.top());
    assert!(
        vcx.debug_bounds("sb-ws-未归属").is_none(),
        "未归属会话不应在工作区区生成伪项目组"
    );

    // 默认下工作区行紧凑展示（未展开组内会话），点击单个工作区行可展开组内 5 条会话与「显示更多」
    let ws_a_hdr: &'static str = Box::leak(format!("sb-ws-{ws_a}").into_boxed_str());
    let ws_b_hdr: &'static str = Box::leak(format!("sb-ws-{ws_b}").into_boxed_str());
    let ws_a_row0_sel: &'static str =
        Box::leak(format!("sb-sess-ws-{}", sessions_a[0].session_id).into_boxed_str());
    let ws_a_row6_sel: &'static str =
        Box::leak(format!("sb-sess-ws-{}", sessions_a[6].session_id).into_boxed_str());
    assert!(
        vcx.debug_bounds(ws_a_row0_sel).is_none(),
        "默认下各工作区行应保持单行紧凑折叠状态"
    );
    let ws_a_btn = vcx.debug_bounds(ws_a_hdr).expect("Alpha 分组头");
    vcx.simulate_click(ws_a_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    // 1. 展开 Alpha 工作区后，超过 5 条会话默认折叠，仅展示前 5 条与「显示更多」
    for (idx, sess) in sessions_a.iter().enumerate() {
        let sel: &'static str =
            Box::leak(format!("sb-sess-ws-{}", sess.session_id).into_boxed_str());
        if idx < WS_SESSION_FOLD_LIMIT {
            assert!(
                vcx.debug_bounds(sel).is_some(),
                "前 {WS_SESSION_FOLD_LIMIT} 条会话应可见: idx={idx}"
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
    assert!(
        vcx.debug_bounds(ws_a_row6_sel).is_some(),
        "展开后第 7 条会话应可见"
    );
    let collapse_b = vcx.debug_bounds(show_more_a).expect("收起按钮");
    vcx.simulate_click(collapse_b.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_a_row6_sel).is_none(),
        "收起后第 7 条会话应重新隐藏"
    );

    // 下方「会话」总览展示全部历史会话（含无工作区会话），且超 5 条也支持「显示更多」展开
    let all_sm = vcx
        .debug_bounds("sb-sessions-show-more")
        .expect("全量会话超过 5 条应渲染「显示更多」");
    vcx.simulate_click(all_sm.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let unassigned_sel: &'static str =
        Box::leak(format!("sb-sess-{unassigned_id}").into_boxed_str());
    assert!(
        vcx.debug_bounds(unassigned_sel).is_some(),
        "全量会话区应包含不属于任何工作区的历史会话"
    );

    // 点击「工作区」大区块折叠按钮应隐藏整个工作区列表，同时下方「会话」区继续可见
    let ws_tog = vcx
        .debug_bounds("sb-workspaces-toggle")
        .expect("工作区折叠按钮");
    vcx.simulate_click(ws_tog.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_a_hdr).is_none(),
        "折叠工作区大区块后工作区项应隐藏"
    );
    assert!(
        vcx.debug_bounds(unassigned_sel).is_some(),
        "折叠工作区大区块后下方会话区应依然可见"
    );
    vcx.simulate_click(ws_tog.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_a_hdr).is_some(),
        "再次展开工作区大区块后工作区项应恢复可见"
    );

    // 批量折叠/展开全部工作区会话
    let beta_row0_sel: &'static str = Box::leak(format!("sb-sess-ws-{beta0_id}").into_boxed_str());
    vcx.simulate_click(ws_toggle_all.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(ws_a_row0_sel).is_none(),
        "已有展开项时点击批量折叠应收起工作区会话"
    );
    let ws_expand_all = vcx
        .debug_bounds("sb-ws-toggle-all")
        .expect("工作区批量展开按钮");
    vcx.simulate_click(ws_expand_all.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds(beta_row0_sel).is_some(),
        "点击批量展开后所有工作区会话均应展开可见"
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

#[gpui_kit::test]
async fn new_unassigned_chat_button_switches_to_no_workspace_and_sends_cleanly(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let prev_ws = zhuye_desktop_host::state::MinimalAgent::workspace_override();

    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    draw_and_settle(&mut vcx);

    let ws_dir = tempfile::tempdir().expect("ws_dir");
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().tokio.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    agent.set_workspace(ws_dir.path().to_path_buf());
    rt.block_on(async {
        *agent.cfg().write() = zhuye_config::ZhuyeConfig::default();
        agent.install_agent_thread().await;
    });
    let mut session_rx = agent.subscribe_session();

    let btn = vcx
        .debug_bounds("sb-new-unassigned-chat")
        .expect("会话区头应渲染新建无工作区会话按钮");
    vcx.simulate_click(btn.center(), Modifiers::default());
    // 事件驱动等待异步 clear_workspace 链路完成：单线程 Tokio 运行时可能被
    // 侧栏全量会话扫描占用（共享隔离 $ZHUYE_HOME + Windows 慢盘），
    // 固定 8×10ms 等待在 Windows CI 上会超时。
    let mut entered_unassigned = false;
    for _ in 0..200 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        draw_and_settle(&mut vcx);
        if vcx.read(|_| agent.is_unassigned_workspace() && agent.active_workspace().is_none()) {
            entered_unassigned = true;
            break;
        }
    }
    assert!(entered_unassigned, "点击后应进入无工作区态");
    assert!(
        vcx.debug_bounds("top-branch-pill").is_none(),
        "无工作区态不应展示分支胶囊"
    );
    assert!(
        vcx.debug_bounds("top-worktree-toggle").is_none(),
        "无工作区态不应展示 Worktree 开关"
    );

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |st, cx| {
                st.set_value("hello without workspace", window, cx);
            });
        });
    });
    draw_and_settle(&mut vcx);
    let send_btn = vcx.debug_bounds("comp-send-btn").expect("发送按钮");
    vcx.simulate_click(send_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let mut started = false;
    for _ in 0..25 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        draw_and_settle(&mut vcx);
        while let Ok(ev) = session_rx.try_recv() {
            if matches!(ev.msg, EventMsg::TurnStarted(_)) {
                started = true;
            }
        }
        let sid_opt = vcx.read(|cx| {
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .loaded_session_id()
                .map(str::to_owned)
        });
        if started && sid_opt.is_some() {
            let sessions =
                zhuye_desktop_host::services::sessions::list_sessions(None, Some(20), Some(0))
                    .unwrap_or_default();
            if let Some(found) = sessions
                .iter()
                .find(|s| sid_opt.as_deref() == Some(s.session_id.to_string().as_str()))
            {
                assert!(
                    found
                        .workspace
                        .as_deref()
                        .is_none_or(|w| w.trim().is_empty()),
                    "无工作区新建会话落盘后 workspace 必须为空而非归属于旧目录: {:?}",
                    found.workspace
                );
                break;
            }
        }
    }
    assert!(started, "无工作区会话点击发送后应真实触发 TurnStarted");

    if let Some(prev) = prev_ws {
        agent.set_workspace(prev);
    }
}
