//! 侧栏工作区目录超过 5 个时折叠为「显示更多」的无头 GPUI 行为测试。

use gpui_kit::{Modifiers, VisualTestContext, px};
use zhuye_protocol::{SessionInfo, ThreadId};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::PreferencesStore;
use crate::ui::harness::sidebar_ws::WS_GROUP_FOLD_LIMIT;
use crate::ui::nav::NavController;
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
async fn sidebar_workspaces_fold_beyond_five_directories(cx: &mut gpui_kit::TestAppContext) {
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
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(720.0)));
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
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

    let ws_paths: Vec<String> = (1..=7)
        .map(|idx| format!("/nonexistent/zhuye-fold-ws-{idx:02}"))
        .collect();
    let sessions: Vec<SessionInfo> = ws_paths
        .iter()
        .enumerate()
        .map(|(idx, ws)| make_session(&format!("工作区会话 {idx}"), ws, idx as i64))
        .collect();

    vcx.update(|_, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.refresh_seq = sb.refresh_seq.wrapping_add(1);
            sb.loading = false;
            sb.workspaces.clear();
            sb.sessions = sessions;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    let ordered_ws: Vec<String> = vcx.read(|cx| {
        let pinned = cx
            .try_global::<PreferencesStore>()
            .map(|p| p.snapshot().pinned_sessions.into_iter().collect())
            .unwrap_or_default();
        sidebar_ent
            .read(cx)
            .collect_sidebar_groups("", &pinned, cx)
            .ws_groups
            .into_iter()
            .map(|(p, _)| p)
            .collect()
    });
    assert!(ordered_ws.len() >= 7, "应至少有 7 个工作区用于验证折叠");

    // 1. 默认折叠：仅展示前 5 个工作区目录，并显示「显示更多」按钮与下方的「会话」区头。
    for (idx, ws) in ordered_ws.iter().enumerate() {
        let sel: &'static str = Box::leak(format!("sb-ws-{ws}").into_boxed_str());
        if idx < WS_GROUP_FOLD_LIMIT {
            assert!(
                vcx.debug_bounds(sel).is_some(),
                "前 5 个工作区应当可见: {ws}"
            );
        } else {
            assert!(
                vcx.debug_bounds(sel).is_none(),
                "第 6 个起默认应当折叠: {ws}"
            );
        }
    }
    let show_more = vcx
        .debug_bounds("sb-workspaces-show-more")
        .expect("超过 5 个工作区时应渲染显示更多开关");
    let sess_hdr = vcx
        .debug_bounds("sb-sessions-header")
        .expect("下方会话区头应依然可视");
    assert!(
        sess_hdr.top() > show_more.bottom(),
        "会话区应位于显示更多下方"
    );

    // 2. 点击「显示更多」展开全部工作区，点击「收起」恢复前 5 个。
    vcx.simulate_click(show_more.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    for ws in &ordered_ws {
        let sel: &'static str = Box::leak(format!("sb-ws-{ws}").into_boxed_str());
        assert!(
            vcx.debug_bounds(sel).is_some(),
            "展开后全部工作区应可见: {ws}"
        );
    }
    let show_less = vcx
        .debug_bounds("sb-workspaces-show-more")
        .expect("展开态仍应保留收起切换行");
    vcx.simulate_click(show_less.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    let hidden_sel: &'static str =
        Box::leak(format!("sb-ws-{}", ordered_ws[WS_GROUP_FOLD_LIMIT]).into_boxed_str());
    assert!(
        vcx.debug_bounds(hidden_sel).is_none(),
        "收起后第 6 个工作区应重新折叠"
    );

    // 3. 搜索筛选关键字时忽略折叠上限，直接暴露隐藏目录中的匹配项。
    vcx.update(|window, cx| {
        sidebar_ent.update(cx, |sb, cx| {
            sb.search_input
                .update(cx, |st, cx| st.set_value("zhuye-fold-ws-07", window, cx));
        });
    });
    draw_and_settle(&mut vcx);
    let ws7_sel: &'static str = Box::leak(format!("sb-ws-{}", ws_paths[6]).into_boxed_str());
    assert!(
        vcx.debug_bounds(ws7_sel).is_some(),
        "搜索应忽略工作区 5 项折叠上限"
    );
}
