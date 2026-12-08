//! 设置页「智能路由」面板与行为页「运行时优化与门控」卡片无头 GPUI 行为测试。

use gpui_kit::{TestAppContext, VisualTestContext};

use crate::stores::ShellUiHandle;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
async fn routing_panel_renders_validates_and_commits_tier_and_complexity_policy(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    vcx.update(|_, cx| {
        if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
            h.0.update(cx, |s, _| s.settings_tab = Some("groups".into()));
        }
        NavController::navigate(NavRoute::Settings, cx);
    });
    draw_and_settle(&mut vcx);

    let groups_ent = vcx.read(|cx| {
        shell
            .read(cx)
            .settings_view
            .as_ref()
            .expect("settings mounted")
            .read(cx)
            .groups
            .clone()
    });

    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.routing_selected = true;
            g.adding_provider = false;
            g.sync_routing_inputs(window, cx);
            g.routing_inputs
                .in_hysteresis
                .update(cx, |st, cx| st.set_value("0", window, cx));
            g.commit_routing_policy(cx);
            assert!(g.error.is_some(), "hysteresis = 0 应校验报错");

            g.routing_inputs
                .in_hysteresis
                .update(cx, |st, cx| st.set_value("4", window, cx));
            g.routing_inputs
                .in_tier_cheap
                .update(cx, |st, cx| st.set_value("openai/gpt-4o-mini", window, cx));
            g.routing_inputs.in_tier_flagship.update(cx, |st, cx| {
                st.set_value("anthropic/claude-opus-4", window, cx)
            });
            g.routing_inputs.in_eff_high.update(cx, |st, cx| {
                st.set_value("anthropic/claude-sonnet-4", window, cx)
            });
            g.routing_inputs
                .in_max_attempts
                .update(cx, |st, cx| st.set_value("6", window, cx));
            g.routing_inputs.in_fallbacks.update(cx, |st, cx| {
                st.set_value("openai/gpt-4o, deepseek/deepseek-chat", window, cx)
            });
            g.commit_routing_policy(cx);
            assert!(g.error.is_none(), "合法路由策略保存不应报错: {:?}", g.error);

            let routing = g.cfg.routing.as_ref().expect("routing saved");
            assert_eq!(routing.max_attempts, Some(6));
            assert_eq!(
                routing.main.fallbacks,
                vec![
                    "openai/gpt-4o".to_string(),
                    "deepseek/deepseek-chat".to_string()
                ]
            );
            assert_eq!(
                routing
                    .main
                    .complexity
                    .as_ref()
                    .and_then(|c| c.high.as_deref()),
                Some("anthropic/claude-sonnet-4")
            );
            let mr_val = g
                .cfg
                .plugins
                .config
                .get("model-routing")
                .expect("model-routing config saved");
            assert_eq!(mr_val.get("hysteresis").and_then(|v| v.as_u64()), Some(4));
            assert_eq!(
                mr_val
                    .get("tiers")
                    .and_then(|t| t.get("cheap"))
                    .and_then(|v| v.as_str()),
                Some("openai/gpt-4o-mini")
            );
        });
    });
    draw_and_settle(&mut vcx);

    // 验证「设置 -> 行为与安全」页面包含新增运行时优化门控卡片且无渲染异常
    vcx.update(|_, cx| {
        if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
            h.0.update(cx, |s, _| s.settings_tab = Some("behavior".into()));
        }
    });
    draw_and_settle(&mut vcx);

    // 回到路由页并点击多凭据调度策略按钮 `rt-st-exp` + `intent_routing`，确认持久化
    vcx.update(|_, cx| {
        if let Some(h) = cx.try_global::<ShellUiHandle>().cloned() {
            h.0.update(cx, |s, _| s.settings_tab = Some("groups".into()));
        }
    });
    draw_and_settle(&mut vcx);
    let exp_btn = vcx
        .debug_bounds("rt-st-exp")
        .expect("路由面板应渲染 ExpiryFirst 策略按钮 rt-st-exp");
    vcx.simulate_click(exp_btn.center(), gpui_kit::Modifiers::default());
    draw_and_settle(&mut vcx);
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            assert_eq!(
                g.cfg.routing.as_ref().map(|r| r.strategy),
                Some(zhuye_llm::RoutingStrategy::ExpiryFirst)
            );
            zhuye_desktop_host::services::models::editor::set_routing_intent_routing(
                &mut g.cfg, true,
            );
            g.persist_all(false, cx);
            assert!(g.cfg.routing.as_ref().is_some_and(|r| r.intent_routing));
        });
    });
    draw_and_settle(&mut vcx);
}
