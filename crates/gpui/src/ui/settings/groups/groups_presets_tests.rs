//! 模型设置「添加供应商」品牌聚合与详情页国内/海外及方案选项卡联动集成测试。

use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext};
use zhuye_desktop_host::services::models::{
    ApiFormat, ConfiguredModelEntry, provider_preset_families,
};

use crate::i18n::{I18nState, Locale};
use crate::stores::ShellUiHandle;
use crate::ui::HarnessAppShell;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::settings::groups_section::GroupsSectionView;
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        vcx.run_until_parked();
    }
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
        I18nState::set_locale(Locale::ZhCn, cx);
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

#[gpui_kit::test]
async fn aggregated_presets_render_16_cards_and_switch_zhipu_bailian_tokenhub_opencode(
    cx: &mut TestAppContext,
) {
    let (_shell, mut vcx, groups_ent) = open_groups_tab(cx);

    // 1. 打开添加页：全部 16 张聚合品牌卡完整渲染，无多余重复卡片
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.promo_slots.clear();
            g.adding_provider = true;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    const EXPECTED_CARD_SELECTORS: &[&str] = &[
        "grp-preset-custom",
        "grp-preset-zhipu",
        "grp-preset-kimi",
        "grp-preset-minimax",
        "grp-preset-deepseek",
        "grp-preset-bailian",
        "grp-preset-xiaomi-mimo",
        "grp-preset-tencent-tokenhub",
        "grp-preset-volcengine-ark",
        "grp-preset-stepfun",
        "grp-preset-openai",
        "grp-preset-anthropic",
        "grp-preset-xai",
        "grp-preset-siliconflow",
        "grp-preset-openrouter",
        "grp-preset-opencode",
        "grp-preset-github-copilot",
        "grp-preset-cursor",
    ];
    assert_eq!(
        provider_preset_families().len(),
        EXPECTED_CARD_SELECTORS.len()
    );
    for sel in EXPECTED_CARD_SELECTORS {
        assert!(
            vcx.debug_bounds(sel).is_some(),
            "添加页应渲染聚合卡片 {sel}"
        );
    }

    // 2. 点击「智谱 AI」卡片：默认创建国内 BigModel Coding Plan，填写 Key 后切到海外 Z.ai 与标准 API
    let zhipu_card = vcx.debug_bounds("grp-preset-zhipu").unwrap();
    vcx.simulate_click(zhipu_card.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);

    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            assert!(!g.adding_provider);
            assert_eq!(g.selected_id.as_deref(), Some("zhipu"));
            assert_eq!(
                g.in_base_url.read(cx).value().as_str(),
                "https://open.bigmodel.cn/api/coding/paas/v4"
            );
            g.in_api_key
                .update(cx, |st, cx| st.set_value("sk-zhipu-draft", window, cx));
        });
    });
    draw_and_settle(&mut vcx);

    // 切到「海外 (Z.ai)」选项卡
    let overseas_tab = vcx
        .debug_bounds("grp-region-overseas")
        .expect("智谱应展示海外选项卡");
    vcx.simulate_click(overseas_tab.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);

    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://api.z.ai/api/coding/paas/v4"
        );
        assert_eq!(
            g.in_api_key.read(cx).value().as_str(),
            "sk-zhipu-draft",
            "未失焦的 API Key 在切换区域后必须保留"
        );
        assert_eq!(
            g.catalog.providers["zhipu"].icon_key.as_deref(),
            Some("zai")
        );
    });

    // 再切到「标准 API」方案选项卡
    let api_tab = vcx
        .debug_bounds("grp-plan-api")
        .expect("智谱应展示标准 API 方案选项卡");
    vcx.simulate_click(api_tab.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);

    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://api.z.ai/api/paas/v4"
        );
    });

    // 3. 创建「阿里云百炼」：国内显示 3 方案，切海外后仅 1 方案故方案选项卡自动隐藏
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| g.create_from_family("bailian", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);

    assert!(vcx.debug_bounds("grp-region-domestic").is_some());
    assert!(vcx.debug_bounds("grp-region-overseas").is_some());
    assert!(vcx.debug_bounds("grp-plan-coding").is_some());
    assert!(vcx.debug_bounds("grp-plan-token-team").is_some());

    let coding_tab = vcx.debug_bounds("grp-plan-coding").unwrap();
    vcx.simulate_click(coding_tab.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://coding.dashscope.aliyuncs.com/v1"
        );
        assert!(
            g.catalog.providers["bailian"].models.is_empty(),
            "预设不应再种入默认模型"
        );
        assert_eq!(
            g.current_format_options(),
            &[ApiFormat::OpenAiChat],
            "百炼 Coding Plan 仅提供 OpenAI Chat 端点"
        );
    });

    let bailian_overseas = vcx.debug_bounds("grp-region-overseas").unwrap();
    vcx.simulate_click(bailian_overseas.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert_eq!(
        vcx.read(|cx| groups_ent.read(cx).in_base_url.read(cx).value().to_string()),
        "https://dashscope-intl.aliyuncs.com/compatible-mode/v1"
    );
    assert!(
        vcx.debug_bounds("grp-plan-coding").is_none(),
        "阿里云百炼海外站仅单一方案，不应渲染多余方案切换栏"
    );

    // 4. 创建「腾讯 TokenHub」：仅渲染广州 / 新加坡接入节点选项卡
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.create_from_family("tencent-tokenhub", window, cx)
        });
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    let sg_tab = vcx
        .debug_bounds("grp-region-overseas")
        .expect("腾讯 TokenHub 应渲染新加坡节点选项卡");
    vcx.simulate_click(sg_tab.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert_eq!(
        vcx.read(|cx| groups_ent.read(cx).in_base_url.read(cx).value().to_string()),
        "https://sg.tokenhub.tencentmaas.com/v1"
    );

    // 5. 创建「OpenCode」：切换 Go / Zen 与 API 格式自动联动 Base URL，单模型厂商不显示多余变体栏
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| g.create_from_family("opencode", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert!(vcx.debug_bounds("grp-region-domestic").is_none());
    assert!(vcx.debug_bounds("grp-plan-go").is_some());
    assert!(vcx.debug_bounds("grp-plan-zen").is_some());

    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.on_api_format_changed(ApiFormat::AnthropicMessages, window, cx)
        });
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert_eq!(
        vcx.read(|cx| groups_ent.read(cx).in_base_url.read(cx).value().to_string()),
        "https://opencode.ai/inference/go/anthropic"
    );

    let zen_tab = vcx.debug_bounds("grp-plan-zen").unwrap();
    vcx.simulate_click(zen_tab.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(g.api_format, ApiFormat::AnthropicMessages);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://opencode.ai/inference/anthropic"
        );
    });

    // 6. 单端点品牌（如 DeepSeek）不应显示额外变体切换栏
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.create_from_family("deepseek", window, cx);
            let gid = g.selected_id.clone().unwrap();
            g.upsert_model_entry(
                &gid,
                None,
                ConfiguredModelEntry::from_model_id("deepseek-chat", true),
                cx,
            );
        });
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert!(vcx.debug_bounds("grp-variant-selectors").is_none());

    // 7. 英文环境下点击智谱默认进入海外 Z.ai（确保按界面语言默认区域生效）
    vcx.update(|window, cx| {
        I18nState::set_locale(Locale::En, cx);
        groups_ent.update(cx, |g, cx| g.create_from_family("zhipu", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert_eq!(
        vcx.read(|cx| groups_ent.read(cx).in_base_url.read(cx).value().to_string()),
        "https://api.z.ai/api/coding/paas/v4"
    );
}

#[gpui_kit::test]
async fn zhipu_format_options_follow_platform_and_region_switch_keeps_protocol(
    cx: &mut TestAppContext,
) {
    let (_shell, mut vcx, groups_ent) = open_groups_tab(cx);

    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| g.create_from_family("zhipu", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.current_format_options(),
            &[
                ApiFormat::AnthropicMessages,
                ApiFormat::OpenAiChat,
                ApiFormat::OpenAiResponses
            ],
            "GLM 平台仅应列出 Anthropic / OpenAI Chat / OpenAI Responses 三种协议"
        );
    });

    // 切到 Anthropic Messages：Base URL 联动到 GLM 的 Anthropic 兼容端点
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.on_api_format_changed(ApiFormat::AnthropicMessages, window, cx)
        });
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://open.bigmodel.cn/api/anthropic"
        );
        assert_eq!(g.api_format, ApiFormat::AnthropicMessages);
        assert_eq!(
            g.current_format_options(),
            &[
                ApiFormat::AnthropicMessages,
                ApiFormat::OpenAiChat,
                ApiFormat::OpenAiResponses
            ]
        );
    });

    // 切到海外 Z.ai：保持 Anthropic 协议并联动 Z.ai 的 Anthropic 兼容端点
    let overseas_tab = vcx
        .debug_bounds("grp-region-overseas")
        .expect("智谱应展示海外选项卡");
    vcx.simulate_click(overseas_tab.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(
            g.in_base_url.read(cx).value().as_str(),
            "https://api.z.ai/api/anthropic"
        );
        assert_eq!(g.api_format, ApiFormat::AnthropicMessages);
    });

    // 填写自定义代理 URL：格式下拉放开为全量协议
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            let gid = g.selected_id.clone().expect("当前选中供应商");
            if let Some(group) = g.cfg.model_group.iter_mut().find(|x| x.id == gid) {
                group.base_url = Some("https://my-gateway.internal/anthropic".into());
            }
            g.select_group(gid, window, cx);
        });
    });
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        assert_eq!(g.current_format_options(), ApiFormat::ALL.as_slice());
    });
}
