//! 设置页「内置提示词」预览交互与智能提示词切换右下角弹窗无头集成测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::{Event, EventMsg, PromptSelection, PromptSwitchedEvent};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn click_id(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing `{selector}`"));
    vcx.simulate_click(bounds.center(), Modifiers::default());
    draw_and_settle(vcx);
}

#[gpui_kit::test]
async fn settings_builtin_prompts_preview_lists_switches_filters_and_copies(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::navigate(NavRoute::Settings, cx);
    });
    draw_and_settle(&mut vcx);

    // 左侧导航必须展示「内置提示词」入口并可切换至全高两栏预览。
    click_id(&mut vcx, "set-nav-prompts");
    let catalog_b = vcx
        .debug_bounds("prompts-preview-catalog")
        .expect("应渲染内置提示词左侧目录栏");
    let header_b = vcx
        .debug_bounds("prompts-preview-header")
        .expect("应渲染右侧提示词预览顶栏");
    assert!(
        header_b.left() >= catalog_b.right() - px(1.0),
        "预览区应位于左侧目录栏右侧: catalog={catalog_b:?} header={header_b:?}"
    );
    assert!(
        vcx.debug_bounds("sp-item-default").is_some(),
        "左栏应包含默认提示词层"
    );
    assert!(
        vcx.debug_bounds("sp-item-glm").is_some(),
        "左栏应包含内置单模型厂商预设 GLM"
    );

    // 点击 GLM 预设：默认展示本方案定制差异，不含 tool.* 段落。
    click_id(&mut vcx, "sp-item-glm");
    let preview_ent = vcx.read(|cx| {
        shell
            .read(cx)
            .settings_view
            .as_ref()
            .expect("settings mounted")
            .read(cx)
            .prompts
            .clone()
            .expect("prompts preview mounted")
    });
    vcx.read(|cx| {
        let pv = preview_ent.read(cx);
        assert_eq!(pv.selected_profile, "glm");
        assert!(!pv.show_inherited, "非默认方案默认聚焦本方案定制段落");
        assert!(
            pv.rendered_markdown.contains("交互式 CLI 编码工具"),
            "GLM 正文应完整呈现: {}",
            pv.rendered_markdown
        );
        assert!(
            !pv.rendered_markdown.contains("`tool.bash`"),
            "默认关闭工具说明时不应混入 tool.* 段落"
        );
    });

    // 切换「全部合并」与「含工具说明」后应包含继承的默认段与工具描述。
    click_id(&mut vcx, "sp-mode-merged");
    click_id(&mut vcx, "sp-toggle-tools");
    vcx.read(|cx| {
        let pv = preview_ent.read(cx);
        assert!(pv.show_inherited);
        assert!(pv.include_tools);
        assert!(pv.rendered_markdown.contains("`system.plan-mode`"));
        assert!(pv.rendered_markdown.contains("`tool.bash`"));
    });

    // 展开多模型厂商分组 Qwen 并选中变体 Qwen3.8-Max。
    click_id(&mut vcx, "sp-grp-qwen");
    click_id(&mut vcx, "sp-item-qwen3.8-max");
    vcx.read(|cx| {
        let pv = preview_ent.read(cx);
        assert_eq!(pv.selected_profile, "qwen3.8-max");
        assert!(pv.visible_sections >= 1);
    });

    // 点击「复制」应将当前预览正文写入剪贴板并弹出轻提示。
    click_id(&mut vcx, "sp-copy");
    vcx.read(|cx| {
        let clip = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        assert!(!clip.is_empty(), "复制按钮应写入非空提示词正文");
        let toasts = cx.global::<AgentStoreHandle>().0.read(cx).state().toasts();
        assert!(
            toasts.iter().any(|t| t.message.contains("剪贴板")),
            "复制后应弹出成功提示: {toasts:?}"
        );
    });
}

#[gpui_kit::test]
async fn smart_prompt_toast_shows_matched_glm_name_in_bottom_right_stack(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        let agent = cx.global::<HostRuntime>().agent.clone();
        let store = cx.global::<AgentStoreHandle>().0.clone();
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[Event::new(
                    "ev-glm",
                    EventMsg::PromptSwitched(PromptSwitchedEvent {
                        action: "auto_model_switch".into(),
                        active_layers: vec![],
                        selection: PromptSelection::Auto,
                        profile: "glm".into(),
                        fallback_reason: None,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    draw_and_settle(&mut vcx);

    assert!(
        vcx.debug_bounds("zhuye-toast-stack").is_some(),
        "右下角 Toast 弹窗栈必须渲染"
    );
    vcx.read(|cx| {
        let toasts = cx.global::<AgentStoreHandle>().0.read(cx).state().toasts();
        assert!(
            toasts
                .iter()
                .any(|t| t.message.contains("智能提示词") && t.message.contains("GLM")),
            "右下角弹窗文案必须明确写出匹配的 GLM 提示词: {toasts:?}"
        );
    });
}
