//! 模型设置页无头 GPUI 行为集成测试（预设添加、模型能力弹窗、启用开关与聊天选择器联动）。

use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Entity, Focusable as _, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use zhuye_desktop_host::services::models::{
    ApiFormat, ConfiguredModelEntry, ModelCapabilityFlags, ModelInputFlags, ProviderPromoSlot,
};

use crate::stores::ShellUiHandle;
use crate::ui::HarnessAppShell;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::settings::model_dialog::{open_model_editor_dialog, state::ModelDialogState};
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn drive_persist_and_settle(vcx: &mut VisualTestContext, groups_ent: &Entity<GroupsSectionView>) {
    let host = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().clone());
    for _ in 0..40 {
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        draw_and_settle(vcx);
        if !vcx.read(|cx| groups_ent.read(cx).busy) {
            break;
        }
    }
}

fn open_groups_tab(
    cx: &mut TestAppContext,
) -> (
    Entity<HarnessAppShell>,
    VisualTestContext,
    Entity<GroupsSectionView>,
) {
    let shell = boot_ui_harness(cx);
    let mut vcx = VisualTestContext::from_window(cx.windows()[0], cx);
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
    (shell, vcx, groups_ent)
}

fn sample_promo_slot() -> ProviderPromoSlot {
    ProviderPromoSlot {
        id: "promo-fast".into(),
        title: "Fast Relay Pro".into(),
        subtitle: "一键填入高速兼容端点".into(),
        badge: "推荐".into(),
        icon_key: "openrouter".into(),
        base_url: "https://promo-relay.example.com/v1".into(),
        api_format: ApiFormat::OpenAiResponses,
        default_models: vec!["gpt-5.4".into()],
    }
}

#[gpui_kit::test]
async fn model_settings_preset_creation_modal_dialog_and_chat_picker_sync(cx: &mut TestAppContext) {
    let (shell, mut vcx, groups_ent) = open_groups_tab(cx);
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.adding_provider = true;
            cx.notify();
        });
        let _ = window;
    });
    draw_and_settle(&mut vcx);

    // 1. 选择「MiniMax M Plan（中国）」预设：自动回填 Base URL / Anthropic 格式，且不预设任何默认模型
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| g.create_from_preset("minimax-m-cn", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);

    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert!(!g.adding_provider, "选中预设后应回到详情页");
        assert_eq!(g.selected_id.as_deref(), Some("minimax-m-cn"));
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://api.minimax.cn/anthropic"
        );
        assert_eq!(g.api_format, ApiFormat::AnthropicMessages);
        let meta = g.catalog.providers.get("minimax-m-cn").unwrap();
        assert!(meta.models.is_empty(), "预设不应再种入默认模型");
        assert_eq!(
            g.current_format_options(),
            &[ApiFormat::AnthropicMessages, ApiFormat::OpenAiChat],
            "MiniMax 平台仅应列出 Anthropic 与 OpenAI Chat 两种协议"
        );
    });

    // 2. 通过「添加供应商 -> 创建自定义供应商」验证 group_id 去重且自动展开高级配置
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| g.create_from_preset("custom", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(g.selected_id.as_deref(), Some("custom"));
        assert!(g.advanced_open, "创建自定义供应商默认展开高级/名称编辑区");
    });

    // 3. 切回 minimax-m-cn，打开「添加模型」原生 Dialog（验证 Root 挂载下 open_dialog 生效）
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.select_group("minimax-m-cn".into(), window, cx)
        });
        open_model_editor_dialog(
            groups_ent.downgrade(),
            "minimax-m-cn".into(),
            None,
            window,
            cx,
        );
    });
    draw_and_settle(&mut vcx);

    vcx.update(|window, cx| {
        assert!(
            window.has_active_dialog(cx),
            "Root 上应成功弹出「添加模型」对话框"
        );
        window.close_dialog(cx);
    });
    draw_and_settle(&mut vcx);

    // 4. 添加自定义扩窗模型（1M + 视觉 + PDF + 推理档位），并验证同步至 [context_windows] 与聊天选择器
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.upsert_model_entry(
                "minimax-m-cn",
                None,
                zhuye_desktop_host::services::models::ConfiguredModelEntry {
                    id: "MiniMax-M3".into(),
                    enabled: true,
                    smart_config: false,
                    context_window: Some(1_000_000),
                    max_output_tokens: Some(64_000),
                    input: ModelInputFlags {
                        text: true,
                        image: true,
                        video: false,
                        pdf: true,
                    },
                    capabilities: ModelCapabilityFlags {
                        structured_output: true,
                        web_search: true,
                        system_in_conversation: false,
                    },
                    effort_levels: vec!["low".into(), "medium".into(), "high".into()],
                    effort_param_mapping: "{\"high\":{\"reasoning_effort\":\"high\"}}".into(),
                },
                cx,
            );
        });
    });
    draw_and_settle(&mut vcx);

    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        let cw = g
            .cfg
            .context_windows
            .as_ref()
            .and_then(|s| s.lookup("MiniMax-M3"));
        assert_eq!(cw, Some(1_000_000));
    });

    // 5. 切回聊天视图并联动检查 ComposerPickersState：启用状态过滤必须实时精确
    drive_persist_and_settle(&mut vcx, &groups_ent);
    let pickers = vcx.read(|cx| {
        shell
            .read(cx)
            .chat
            .read(cx)
            .composer
            .read(cx)
            .pickers
            .clone()
    });
    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| {
            p.refresh_all(cx);
        });
    });
    draw_and_settle(&mut vcx);

    vcx.read(|cx| {
        let names: Vec<&str> = pickers
            .read(cx)
            .model_targets
            .iter()
            .filter(|t| t.group == "minimax-m-cn")
            .map(|t| t.model.as_str())
            .collect();
        assert_eq!(names, vec!["MiniMax-M3"]);
    });

    // 关闭单个模型开关后该模型从聊天选择器隐藏，重新开启后恢复
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.toggle_model_enabled("MiniMax-M3", false, cx)
        });
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| p.refresh_all(cx));
    });
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            !pickers
                .read(cx)
                .model_targets
                .iter()
                .any(|t| t.group == "minimax-m-cn" && !t.model.is_empty()),
            "关闭模型开关后其不应出现在聊天底部模型选择器中"
        );
    });
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.toggle_model_enabled("MiniMax-M3", true, cx)
        });
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| p.refresh_all(cx));
    });
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        let names: Vec<&str> = pickers
            .read(cx)
            .model_targets
            .iter()
            .filter(|t| t.group == "minimax-m-cn")
            .map(|t| t.model.as_str())
            .collect();
        assert_eq!(names, vec!["MiniMax-M3"]);
    });

    // 关闭整组供应商开关后，该供应商名下全部模型从聊天选择器中隐藏
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| g.toggle_provider_enabled(false, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| p.refresh_all(cx));
    });
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            !pickers
                .read(cx)
                .model_targets
                .iter()
                .any(|t| t.group == "minimax-m-cn"),
            "停用供应商后，其模型不应出现在聊天底部模型选择器中"
        );
    });
}

#[gpui_kit::test]
async fn model_dialog_smart_config_autofills_and_reset_clears(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    let dlg = vcx.update(|window, cx| cx.new(|cx| ModelDialogState::new(None, window, cx)));

    vcx.update(|window, cx| {
        dlg.update(cx, |this, cx| {
            // 空 ID 提交应提示错误
            assert!(this.build_entry(true, cx).is_err());
            this.in_model_id
                .update(cx, |st, cx| st.set_value("gpt-4o", window, cx));
            this.apply_smart_from_input(window, cx);
        });
    });

    vcx.read(|cx| {
        let entry = dlg
            .read(cx)
            .build_entry(true, cx)
            .expect("valid gpt-4o entry");
        assert!(entry.context_window.is_some());
        assert!(entry.input.image, "gpt-4o 开启智能配置应自动勾选图片输入");
    });

    vcx.update(|window, cx| {
        dlg.update(cx, |this, cx| this.reset_form(window, cx));
    });
    vcx.read(|cx| {
        let state = dlg.read(cx);
        assert!(state.in_model_id.read(cx).value().is_empty());
        assert!(!state.input_image);
        assert!(state.effort_levels.is_empty());
    });
}

#[gpui_kit::test]
async fn detail_pane_scrolls_uniformly_while_promo_and_header_stay_pinned(cx: &mut TestAppContext) {
    let (_shell, mut vcx, groups_ent) = open_groups_tab(cx);

    // 写入 1 个顶部广告位与 24 个模型条目，验证顶区固定不滚而下方表单与模型列表随滚轮统一垂直滚动
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.promo_slots = vec![sample_promo_slot()];
            g.create_from_preset("openai", window, cx);
            let gid = g.selected_id.clone().expect("created group selected");
            if let Some(meta) = g.catalog.providers.get_mut(&gid) {
                meta.models = (0..24)
                    .map(|idx| ConfiguredModelEntry::from_model_id(format!("model-{idx}"), false))
                    .collect();
            }
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    let promo_before = vcx
        .debug_bounds("grp-top-promo-slot")
        .expect("顶部广告位应已挂载");
    let header_before = vcx
        .debug_bounds("grp-detail-header")
        .expect("供应商头部应已挂载");
    let base_url_before = vcx
        .debug_bounds("grp-base-url-box")
        .expect("Base URL 表单应已挂载");
    let detail_scroll_bounds = vcx
        .debug_bounds("grp-detail-scroll")
        .expect("右侧详情滚动容器应已挂载");
    let first_row_before = vcx
        .debug_bounds("grp-model-row-0")
        .expect("第一条模型行应已渲染");

    // 在右侧详情容器内向下滚动，表单与模型列表应同步上移而顶区广告与标题固定
    vcx.simulate_event(ScrollEvent {
        position: detail_scroll_bounds.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-180.0))),
        ..Default::default()
    });
    draw_and_settle(&mut vcx);

    let promo_after = vcx.debug_bounds("grp-top-promo-slot").unwrap();
    let header_after = vcx.debug_bounds("grp-detail-header").unwrap();
    let base_url_after = vcx.debug_bounds("grp-base-url-box").unwrap();
    let first_row_after = vcx.debug_bounds("grp-model-row-0").unwrap();

    assert_eq!(
        promo_after.origin.y, promo_before.origin.y,
        "广告位不可滚动"
    );
    assert_eq!(
        header_after.origin.y, header_before.origin.y,
        "顶部栏不可滚动"
    );
    assert!(
        base_url_after.origin.y < base_url_before.origin.y,
        "详情表单应随滚轮向上滚动"
    );
    assert!(
        first_row_after.origin.y < first_row_before.origin.y,
        "模型列表行应随详情容器一并向上滚动"
    );

    // 点击顶部广告位，自动填入 Base URL + API 格式并聚焦 API Key 输入框等待用户填 key
    let promo_card = vcx
        .debug_bounds("grp-promo-card-0")
        .expect("广告位卡片应可点击");
    vcx.simulate_click(promo_card.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    vcx.update(|window, cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://promo-relay.example.com/v1"
        );
        assert_eq!(g.api_format, ApiFormat::OpenAiResponses);
        assert!(
            g.in_api_key.focus_handle(cx).is_focused(window),
            "点击广告位后应自动聚焦 API Key 输入框等待填写"
        );
    });
}

#[gpui_kit::test]
async fn add_provider_presets_merges_zhipu_and_hides_empty_promo_slot(cx: &mut TestAppContext) {
    let (_shell, mut vcx, groups_ent) = open_groups_tab(cx);

    // 1. 默认无广告：不显示广告位与冗余「其他」标题，智谱与自定义/其他供应商同处下方列表
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.promo_slots.clear();
            g.create_from_preset("openai", window, cx);
            g.adding_provider = true;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    assert!(
        vcx.debug_bounds("grp-top-promo-slot").is_none(),
        "无广告时添加供应商页顶部不应渲染广告位"
    );
    assert!(
        vcx.debug_bounds("grp-preset-list-heading").is_none(),
        "无广告时不应对唯一列表渲染冗余「其他」分组标题"
    );
    let custom_b = vcx
        .debug_bounds("grp-preset-custom")
        .expect("应渲染自定义卡片");
    let zhipu_b = vcx
        .debug_bounds("grp-preset-zhipu")
        .expect("智谱聚合预设应渲染在下方列表");
    let kimi_b = vcx
        .debug_bounds("grp-preset-kimi")
        .expect("Kimi 聚合预设应渲染");
    let bailian_b = vcx
        .debug_bounds("grp-preset-bailian")
        .expect("阿里云百炼聚合预设应渲染");
    let opencode_b = vcx
        .debug_bounds("grp-preset-opencode")
        .expect("OpenCode 聚合预设应渲染");
    assert!(
        vcx.debug_bounds("grp-preset-bigmodel-coding").is_none()
            && vcx.debug_bounds("grp-preset-zai-coding").is_none()
            && vcx.debug_bounds("grp-preset-opencode-go-chat").is_none(),
        "重复的同品牌/同套餐/同协议变体卡片不应再平铺在添加页"
    );
    assert_eq!(
        custom_b.origin.y, zhipu_b.origin.y,
        "首行应并排展示自定义与智谱"
    );
    assert!(
        kimi_b.origin.y > zhipu_b.origin.y
            && bailian_b.origin.y > kimi_b.origin.y
            && opencode_b.origin.y > bailian_b.origin.y
    );

    // 2. 配置多条广告位使下方 8 行列表超出视口：顶部固定不随列表滚动，点击在新建模式创建新供应商而非覆盖已有组
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.promo_slots = (0..26).map(|_| sample_promo_slot()).collect();
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    let promo_before = vcx
        .debug_bounds("grp-top-promo-slot")
        .expect("有广告时顶部应渲染广告位");
    let scroll_b = vcx
        .debug_bounds("grp-preset-scroll")
        .expect("应存在可滚动预设列表容器");
    let custom_before = vcx.debug_bounds("grp-preset-custom").unwrap();
    assert!(vcx.debug_bounds("grp-preset-list-heading").is_some());
    assert!(promo_before.origin.y < scroll_b.origin.y);

    vcx.simulate_event(ScrollEvent {
        position: scroll_b.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
        ..Default::default()
    });
    draw_and_settle(&mut vcx);

    let promo_after = vcx.debug_bounds("grp-top-promo-slot").unwrap();
    let custom_after = vcx.debug_bounds("grp-preset-custom").unwrap();
    assert_eq!(
        promo_after.origin.y, promo_before.origin.y,
        "顶部广告位不可滚动"
    );
    assert!(
        custom_after.origin.y < custom_before.origin.y,
        "下方列表应可滚动"
    );

    let card = vcx.debug_bounds("grp-promo-card-0").unwrap();
    vcx.simulate_click(card.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    vcx.update(|window, cx| {
        let g = groups_ent.read(cx);
        assert!(!g.adding_provider);
        assert_eq!(g.selected_id.as_deref(), Some("promo-fast"));
        assert!(g.cfg.model_group.iter().any(|m| m.id == "openai"));
        assert!(g.in_api_key.focus_handle(cx).is_focused(window));
    });
}
