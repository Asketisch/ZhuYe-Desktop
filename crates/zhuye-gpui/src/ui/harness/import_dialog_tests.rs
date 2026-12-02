//! 外部 Agent 会话导入向导 GPUI 无头集成测试（入口唤起、隔离扫描、预演与真实落盘刷新）。

use std::time::Duration;

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::domain::session_import::{
    ImportSourceKind, discover_sessions_with_home, session_exists_in_base,
};
use zhuye_protocol::ThreadId;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::ui::harness::import_dialog::open_import_sessions_dialog_scoped;
use crate::ui::harness::palette_catalog::{PaletteAction, execute_palette_action, palette_catalog};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

/// 驱动 `boot_for_test` 的单线程 Tokio 运行时，直到断言条件满足。
fn pump_until(vcx: &mut VisualTestContext, mut pred: impl FnMut(&mut VisualTestContext) -> bool) {
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().tokio.clone());
    for _ in 0..200 {
        settle(vcx);
        if pred(vcx) {
            return;
        }
        rt.block_on(async {
            tokio::time::sleep(Duration::from_millis(10)).await;
        });
    }
    settle(vcx);
}

#[gpui_kit::test]
async fn import_dialog_discovers_previews_and_imports_external_sessions(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    settle(&mut vcx);

    // 1) 侧栏导入入口与命令面板目录均存在
    assert!(
        vcx.debug_bounds("sb-import-sessions").is_some(),
        "侧栏会话标题区应挂载外部会话导入按钮"
    );

    // 2) 在完全隔离临时主目录与临时 Rollout 目录创建示例外部会话
    let tmp = tempfile::tempdir().unwrap();
    let fake_home = tmp.path().join("home");
    let fake_base = tmp.path().join("zhuye_sessions");
    let proj_dir = fake_home.join(".claude").join("projects").join("demo-ws");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let tid = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    let sample_claude = format!(
        r#"{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-20T10:00:00Z","cwd":"/demo/ws","message":{{"role":"user","content":"导入向导测试问题"}}}}
{{"type":"assistant","sessionId":"{tid}","timestamp":"2026-10-20T10:00:02Z","message":{{"role":"assistant","model":"anthropic/claude-sonnet-4-5","content":[{{"type":"text","text":"已完成分析"}}]}}}}
{{"type":"ai-title","sessionId":"{tid}","aiTitle":"外部对话测试标题"}}"#
    );
    std::fs::write(proj_dir.join(format!("{tid}.jsonl")), sample_claude).unwrap();

    // 3) 打开绑定隔离目录的导入弹窗并执行发现
    let dlg_state = vcx.update(|window, cx| {
        open_import_sessions_dialog_scoped(
            Some(fake_base.clone()),
            Some(fake_home.clone()),
            true,
            window,
            cx,
        )
    });

    pump_until(&mut vcx, |vcx| {
        vcx.read(|cx| !dlg_state.read(cx).loading && !dlg_state.read(cx).items.is_empty())
    });

    assert!(
        vcx.debug_bounds("import-dlg-root").is_some(),
        "外部会话导入弹窗应成功挂载到窗口 Root"
    );
    vcx.read(|cx| {
        let st = dlg_state.read(cx);
        assert_eq!(st.items.len(), 1);
        assert_eq!(st.items[0].kind, ImportSourceKind::ClaudeCode);
        assert_eq!(st.items[0].title, "外部对话测试标题");
        assert_eq!(st.selected.len(), 1);
    });

    // 4) 先走 dry_run 预演：报告产出但目录保持为空
    vcx.update(|_, cx| {
        dlg_state.update(cx, |s, cx| {
            s.dry_run = true;
            s.run_import(cx);
        });
    });
    pump_until(&mut vcx, |vcx| {
        vcx.read(|cx| !dlg_state.read(cx).running && dlg_state.read(cx).report.is_some())
    });
    assert!(
        vcx.debug_bounds("import-dlg-report").is_some(),
        "预演结束后应就地渲染导入汇总卡"
    );
    let pre = discover_sessions_with_home(&fake_base, Some(&fake_home), ImportSourceKind::Auto);
    assert_eq!(pre.len(), 1);
    assert!(!pre[0].already_exists);

    // 5) 关闭 dry_run 真实落盘：隔离目录可见该导入会话
    vcx.update(|_, cx| {
        dlg_state.update(cx, |s, cx| {
            s.dry_run = false;
            s.run_import(cx);
        });
    });
    pump_until(&mut vcx, |vcx| {
        vcx.read(|cx| {
            let st = dlg_state.read(cx);
            !st.running && st.report.as_ref().is_some_and(|r| !r.dry_run)
        })
    });

    let parsed_tid = ThreadId::parse_str(tid).unwrap();
    assert!(session_exists_in_base(&fake_base, parsed_tid));
    let post = discover_sessions_with_home(&fake_base, Some(&fake_home), ImportSourceKind::Auto);
    assert_eq!(post.len(), 1);
    assert!(post[0].already_exists);
}

#[gpui_kit::test]
async fn import_dialog_entrypoints_search_filter_and_open_session_flow(cx: &mut TestAppContext) {
    // 按坐标点击侧栏入口依赖进程级工作区稳定，持锁与工作区改动方串行化。
    let _ws_guard = crate::ui::tests::WORKSPACE_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    settle(&mut vcx);

    // 1) 点击侧栏导入按钮应呼出导入弹窗，点击关闭按钮应收起
    let sb_btn = vcx
        .debug_bounds("sb-import-sessions")
        .expect("侧栏导入按钮应存在");
    vcx.simulate_click(sb_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("import-dlg-root").is_some());
    let close_btn = vcx
        .debug_bounds("import-dlg-close")
        .expect("弹窗关闭按钮应存在");
    vcx.simulate_click(close_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("import-dlg-root").is_none());

    // 2) 命令面板目录包含导入条目，执行 OpenImportDialog 可打开弹窗
    assert!(
        palette_catalog().iter().any(|item| item.id == "ses.import"
            && matches!(item.action, PaletteAction::OpenImportDialog))
    );
    vcx.update(|window, cx| {
        execute_palette_action(PaletteAction::OpenImportDialog, window, cx);
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("import-dlg-root").is_some());
    let close_btn = vcx.debug_bounds("import-dlg-close").unwrap();
    vcx.simulate_click(close_btn.center(), Modifiers::default());
    settle(&mut vcx);

    // 3) 设置页常规分区包含导入入口按钮，点击可打开弹窗
    vcx.update(|_, cx| {
        NavController::navigate(NavRoute::Settings, cx);
    });
    settle(&mut vcx);
    let set_btn = vcx
        .debug_bounds("set-open-import")
        .expect("设置页外部会话导入按钮应存在");
    vcx.simulate_click(set_btn.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("import-dlg-root").is_some());
    let close_btn = vcx.debug_bounds("import-dlg-close").unwrap();
    vcx.simulate_click(close_btn.center(), Modifiers::default());
    settle(&mut vcx);

    // 4) 多来源隔离扫描 + 搜索筛选 + 清空/全选 + 落盘后点击「打开会话」跳转
    let tmp = tempfile::tempdir().unwrap();
    let fake_home = tmp.path().join("home");
    let fake_base = tmp.path().join("sessions");
    let claude_dir = fake_home.join(".claude").join("projects").join("alpha");
    let codex_dir = fake_home
        .join(".codex")
        .join("sessions")
        .join("2026")
        .join("11");
    std::fs::create_dir_all(&claude_dir).unwrap();
    std::fs::create_dir_all(&codex_dir).unwrap();

    let cid = "77777777-8888-4999-8aaa-bbbbbbbbbbbb";
    let xid = "88888888-9999-4aaa-8bbb-cccccccccccc";
    std::fs::write(
        claude_dir.join(format!("{cid}.jsonl")),
        format!(
            r#"{{"type":"user","sessionId":"{cid}","timestamp":"2026-11-01T09:00:00Z","cwd":"/ws/alpha","message":{{"role":"user","content":"Alpha 问题"}}}}
{{"type":"assistant","sessionId":"{cid}","timestamp":"2026-11-01T09:00:02Z","message":{{"role":"assistant","model":"anthropic/claude-sonnet-4-5","content":[{{"type":"text","text":"Alpha 回答"}}]}}}}"#
        ),
    )
    .unwrap();
    std::fs::write(
        codex_dir.join(format!("rollout-{xid}.jsonl")),
        format!(
            r#"{{"timestamp":"2026-11-02T10:00:00Z","type":"session_meta","payload":{{"id":"{xid}","cwd":"/ws/beta"}}}}
{{"timestamp":"2026-11-02T10:00:01Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"Beta 任务"}}]}}}}"#
        ),
    )
    .unwrap();

    let dlg_state = vcx.update(|window, cx| {
        open_import_sessions_dialog_scoped(
            Some(fake_base.clone()),
            Some(fake_home.clone()),
            true,
            window,
            cx,
        )
    });
    pump_until(&mut vcx, |vcx| {
        vcx.read(|cx| !dlg_state.read(cx).loading && dlg_state.read(cx).items.len() == 2)
    });

    // 搜索关键词筛选只命中 Codex 会话，再清空筛选恢复 2 条
    vcx.update(|window, cx| {
        let search = dlg_state.read(cx).search_input.clone();
        search.update(cx, |s, cx| s.set_value("Beta", window, cx));
        assert_eq!(dlg_state.read(cx).filtered_items(cx).len(), 1);
        dlg_state.update(cx, |st, cx| {
            st.select_filtered(false, true, cx);
            assert!(st.selected.is_empty());
            st.select_filtered(true, false, cx);
            assert_eq!(st.selected.len(), 1);
        });
        search.update(cx, |s, cx| s.set_value("", window, cx));
    });
    settle(&mut vcx);

    vcx.update(|_, cx| {
        dlg_state.update(cx, |st, cx| st.run_import(cx));
    });
    pump_until(&mut vcx, |vcx| {
        vcx.read(|cx| {
            let st = dlg_state.read(cx);
            !st.running && st.report.as_ref().is_some_and(|r| !r.dry_run)
        })
    });
    settle(&mut vcx);

    // 报告卡出现「打开会话」按钮，点击后关窗并切换至对应导入会话
    let open_btn = vcx
        .debug_bounds("imp-open-0-88888888-9999-4aaa-8bbb-cccccccccccc")
        .expect("真实导入后报告卡应渲染打开会话按钮");
    vcx.simulate_click(open_btn.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.update(|_, cx| {
        let nav_ent = NavController::entity(cx);
        let nav = nav_ent.read(cx);
        assert_eq!(nav.route, NavRoute::Chat);
        assert_eq!(nav.active_session_id.as_deref(), Some(xid));
    });
    assert!(vcx.debug_bounds("import-dlg-root").is_none());
}
