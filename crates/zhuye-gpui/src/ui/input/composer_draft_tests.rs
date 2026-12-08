//! 输入框草稿生命周期回归测试：防止首页发送任务后残留旧文字、切会话串稿与 `/clear` 污染。

use gpui_kit::{Focusable as _, TestAppContext, VisualTestContext, px};

use crate::app::HostRuntime;
use crate::stores::preferences::NEW_SESSION_DRAFT_KEY;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn focus_textarea(
    vcx: &mut VisualTestContext,
    composer: &gpui_kit::Entity<crate::ui::input::ComposerView>,
) {
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea.update(cx, |ta, cx| {
                ta.focus_handle(cx).focus(window, cx);
            });
        });
    });
    settle(vcx);
}

#[gpui_kit::test]
async fn home_submit_clears_new_session_draft_so_next_home_is_empty(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);

    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    agent.mark_install_started();

    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    focus_textarea(&mut vcx, &composer);

    // 1. 在开屏首页输入上个任务文字，确认已暂存至内存首页草稿。
    vcx.simulate_input("上个任务输入的文字");
    settle(&mut vcx);
    vcx.read(|cx| {
        assert_eq!(
            composer.read(cx).textarea.read(cx).value().as_ref(),
            "上个任务输入的文字"
        );
        assert_eq!(
            cx.global::<PreferencesStore>()
                .read_draft(NEW_SESSION_DRAFT_KEY),
            "上个任务输入的文字"
        );
    });

    // 2. 发送任务：AgentStore 会先创建正式会话 ID，发送后首页草稿 `"__new__"` 必须同步清空。
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| comp.submit(window, cx));
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        let store = cx.global::<AgentStoreHandle>().0.read(cx);
        assert!(
            store.state().loaded_session_id().is_some(),
            "首页首条提交应立即分配正式会话 ID"
        );
        assert!(
            composer.read(cx).textarea.read(cx).value().is_empty(),
            "发送后输入框必须立即清空"
        );
        assert!(
            cx.global::<PreferencesStore>()
                .read_draft(NEW_SESSION_DRAFT_KEY)
                .is_empty(),
            "首页任务转正提交后不得残留 __new__ 草稿"
        );
    });

    // 3. 返回开屏首页（新建任务）：输入框必须保持空白，不得复现上个任务的文字。
    vcx.update(|_, cx| {
        let store = cx.global::<AgentStoreHandle>().0.clone();
        store.update(cx, |s, cx| s.clear_to_home(cx));
        NavController::go_home(cx);
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            composer.read(cx).textarea.read(cx).value().is_empty(),
            "回到开屏首页后输入框不得残留上个任务文字"
        );
    });
}

#[gpui_kit::test]
async fn switching_sessions_and_clear_slash_isolate_drafts_cleanly(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());

    // 先在首页留一段未发草稿，验证切会话过渡态（clear_to_home -> load_and_bind）不会把首页草稿串入目标会话。
    vcx.update(|_, cx| {
        cx.global::<PreferencesStore>()
            .write_draft(NEW_SESSION_DRAFT_KEY, "首页未发临时文字");
    });

    // 进入会话 A 并输入未发草稿。
    vcx.update(|_, cx| {
        NavController::open_session("sess-a", cx);
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-a".to_string(), &[], &agent, cx);
        });
    });
    settle(&mut vcx);
    focus_textarea(&mut vcx, &composer);
    vcx.simulate_input("会话A未发草稿");
    settle(&mut vcx);

    // 切换到无草稿的会话 B（模拟 chat_ops 先 clear_to_home 再 hydrate 的真实顺序）。
    vcx.update(|_, cx| {
        NavController::open_session("sess-b", cx);
        store.update(cx, |s, cx| s.clear_to_home(cx));
    });
    settle(&mut vcx);
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-b".to_string(), &[], &agent, cx);
        });
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            composer.read(cx).textarea.read(cx).value().is_empty(),
            "切到无草稿的会话 B 时不得残留会话 A 或首页草稿，实际={:?}",
            composer.read(cx).textarea.read(cx).value()
        );
    });

    // 切回会话 A 应完整恢复会话 A 的未发草稿。
    vcx.update(|_, cx| {
        NavController::open_session("sess-a", cx);
        store.update(cx, |s, cx| {
            s.hydrate_session_typed("sess-a".to_string(), &[], &agent, cx);
        });
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        assert_eq!(
            composer.read(cx).textarea.read(cx).value().as_ref(),
            "会话A未发草稿"
        );
    });

    // 在会话 A 执行 `/clear`：应清除会话 A 的草稿，不得残留 `/clear`。
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.prefill("/clear".to_string(), None, window, cx);
            comp.submit(window, cx);
        });
    });
    settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            cx.global::<PreferencesStore>()
                .read_draft("sess-a")
                .is_empty(),
            "执行 /clear 后不得在原会话草稿中残留 /clear"
        );
    });
}
