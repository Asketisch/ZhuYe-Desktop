//! 上下文进度条（输入卡左侧环与检查器环）未使用态呈中性空轨的无头 GPUI 行为测试。

use gpui_kit::{VisualTestContext, px};
use zhuye_protocol::Event;
use zhuye_protocol::event_msg::{EventMsg, TokenCountEvent};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::{AgentStoreHandle, DockTabKind, InspectorTab};
use crate::theme::UiPrefs;
use crate::theme::tokens::ZhuyeTheme;
use crate::ui::input::context_pill::{context_ring_color, context_ring_percentages};
use crate::ui::nav::{NavController, ShellActions};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[test]
fn context_ring_color_uses_neutral_track_when_unused() {
    let t = ZhuyeTheme::from_mode(true, true, &UiPrefs::default());
    assert_eq!(context_ring_color(0.0, &t), t.fg_4);
    assert_eq!(context_ring_color(12.5, &t), t.accent);
    assert_eq!(context_ring_color(75.0, &t), t.warn);
    assert_eq!(context_ring_color(90.0, &t), t.danger);
    assert_eq!(context_ring_percentages(0, 1_000_000), (0.0, 100));
}

#[gpui_kit::test]
async fn context_ring_renders_empty_track_on_new_session_and_after_clear_to_home(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1360.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
        ShellActions::set_inspector_tab(InspectorTab::Overview, cx);
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());

    // 1. 初始未使用会话：输入卡与检查器均显示空轨标记，无活跃环残影。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_context_window_size_for_test(Some(100_000));
            st.set_tokens_for_test(None);
            cx.notify();
        });
    });
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("comp-ctx-ring-empty").is_some(),
        "未使用时模型左侧上下文环必须呈空轨态"
    );
    assert!(vcx.debug_bounds("comp-ctx-ring-active").is_none());
    assert!(
        vcx.debug_bounds("inspector-ctx-ring-empty").is_some(),
        "未使用时检查器上下文环必须呈空轨态"
    );

    // 2. 注入真实用量：两个进度环同步切换为活跃态。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            let st = s.state_mut_for_test();
            st.set_loaded_session_id_for_test(Some("sess-used".into()));
            st.set_context_window_size_for_test(Some(100_000));
            s.ingest_foreground_batch(
                &[Event::new(
                    "t-used",
                    EventMsg::TokenCount(TokenCountEvent {
                        input_tokens: 45_000,
                        output_tokens: 5_000,
                        total_tokens: 50_000,
                        model: Some("openai/gpt-4o".into()),
                        ..TokenCountEvent::default()
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("comp-ctx-ring-active").is_some());
    assert!(vcx.debug_bounds("inspector-ctx-ring-active").is_some());

    // 3. 切回新会话（clear_to_home）：必须切回中性空轨态，隔离旧会话过渡动画。
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.clear_to_home(cx);
            s.state_mut_for_test()
                .set_context_window_size_for_test(Some(100_000));
            cx.notify();
        });
    });
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("comp-ctx-ring-empty").is_some(),
        "切回空白会话后模型左侧上下文环应切回空轨态"
    );
    assert!(
        vcx.debug_bounds("inspector-ctx-ring-empty").is_some(),
        "切回空白会话后检查器上下文环应切回空轨态"
    );
}
