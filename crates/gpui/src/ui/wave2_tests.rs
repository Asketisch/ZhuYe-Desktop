//! Wave 2 工作台、设置中心与知识扩展路由的无头 GPUI 行为测试。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, Pixels, TestAppContext, VisualTestContext, px};
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;

use crate::i18n::{I18nState, Locale, t};
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::settings::sections::serialize_and_validate_cfg;
use crate::ui::tests::boot_ui_harness;

#[test]
fn settings_model_group_toml_roundtrip_validates() {
    let mut cfg = ZhuyeConfig::default();
    cfg.active.group = Some("openai".into());
    cfg.model_group.push(ModelGroupSection {
        id: "openai".into(),
        label: Some("OpenAI".into()),
        endpoint: "openai".into(),
        base_url: Some("https://api.openai.com/v1".into()),
        model: Some("gpt-4o".into()),
        auto_compact: Some(0.85),
        ..Default::default()
    });
    let toml = serialize_and_validate_cfg(&cfg).expect("valid config serializes and validates");
    assert!(toml.contains("[[model_group]]"));
    assert!(toml.contains("gpt-4o"));
}

#[gpui_kit::test]
async fn wave2_secondary_routes_mount_and_switch_cleanly(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);

    for route in [
        NavRoute::Files,
        NavRoute::Git,
        NavRoute::Memory,
        NavRoute::Models,
        NavRoute::Prompts,
        NavRoute::Mcp,
        NavRoute::Marketplace,
        NavRoute::Permissions,
        NavRoute::Settings,
    ] {
        cx.update(|cx| {
            NavController::navigate(route, cx);
            assert_eq!(NavController::entity(cx).read(cx).route, route);
        });
        cx.run_until_parked();
    }

    cx.update(|cx| {
        NavController::go_chat(cx);
        assert_eq!(NavController::entity(cx).read(cx).route, NavRoute::Home);
    });
}

/// 推进异步任务并重绘一帧测试窗口，使最新布局边界与辅助树快照就绪。
fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

/// 校验弹窗位于对应触发按钮正上方且保持紧凑菜单宽度。
fn assert_popover_above(
    popup: gpui_kit::Bounds<Pixels>,
    trigger: gpui_kit::Bounds<Pixels>,
    label: &str,
) {
    assert!(
        popup.bottom() <= trigger.top() + px(1.0),
        "{label} 应展现在按钮上方: popup={popup:?}, trigger={trigger:?}"
    );
    assert!(
        trigger.top() - popup.bottom() <= px(24.0),
        "{label} 应紧贴按钮上沿而非飘在会话顶部: popup={popup:?}, trigger={trigger:?}"
    );
    assert!(
        popup.size.width <= px(360.0),
        "{label} 宽度应匹配下拉菜单而非横跨输入框: popup={popup:?}"
    );
}

#[gpui_kit::test]
async fn locale_switch_updates_placeholders_and_ui_labels(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    // 先锁定为英文基线并渲染主视图，确认英文占位符正确。
    vcx.update(|_, cx| I18nState::set_locale(Locale::En, cx));
    draw_and_settle(&mut vcx);

    let (textarea_id, search_id) = vcx.read(|cx| {
        let s = shell.read(cx);
        (
            s.chat.read(cx).composer.read(cx).textarea.entity_id(),
            s.sidebar.read(cx).search_input.entity_id(),
        )
    });
    let en_composer_ph = t("composer.placeholder", Locale::En);
    let zh_composer_ph = t("composer.placeholder", Locale::ZhCn);
    let en_sidebar_ph = t("sidebar.searchPlaceholder", Locale::En);
    let zh_sidebar_ph = t("sidebar.searchPlaceholder", Locale::ZhCn);
    assert_ne!(en_composer_ph, zh_composer_ph);
    assert_ne!(en_sidebar_ph, zh_sidebar_ph);
    assert!(!zh_composer_ph.is_ascii());
    assert!(!zh_sidebar_ph.is_ascii());

    vcx.update(|window, _| {
        assert_eq!(
            window.find(("input", textarea_id)).placeholder(),
            Some(en_composer_ph.as_str())
        );
        assert_eq!(
            window.find(("input", search_id)).placeholder(),
            Some(en_sidebar_ph.as_str())
        );
    });

    // 打开设置页并真实点击“中文”切换按钮，验证语言状态与全局输入框占位符即时同步。
    vcx.update(|_, cx| NavController::open_settings_tab("general", cx));
    draw_and_settle(&mut vcx);

    let zh_btn = vcx
        .debug_bounds("set-loc-zh")
        .expect("设置页常规面板应渲染中文切换按钮");
    vcx.simulate_click(zh_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    vcx.update(|_, cx| {
        assert_eq!(I18nState::current_locale(cx), Locale::ZhCn);
        NavController::go_chat(cx);
    });
    draw_and_settle(&mut vcx);

    vcx.update(|window, _| {
        assert_eq!(
            window.find(("input", textarea_id)).placeholder(),
            Some(zh_composer_ph.as_str())
        );
        assert_eq!(
            window.find(("input", search_id)).placeholder(),
            Some(zh_sidebar_ph.as_str())
        );
    });

    // 再切换回英文，验证双向即时刷新。
    vcx.update(|_, cx| NavController::open_settings_tab("general", cx));
    draw_and_settle(&mut vcx);
    let en_btn = vcx
        .debug_bounds("set-loc-en")
        .expect("设置页常规面板应渲染 English 切换按钮");
    vcx.simulate_click(en_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    vcx.update(|_, cx| {
        assert_eq!(I18nState::current_locale(cx), Locale::En);
        NavController::go_chat(cx);
    });
    draw_and_settle(&mut vcx);

    vcx.update(|window, _| {
        assert_eq!(
            window.find(("input", textarea_id)).placeholder(),
            Some(en_composer_ph.as_str())
        );
        assert_eq!(
            window.find(("input", search_id)).placeholder(),
            Some(en_sidebar_ph.as_str())
        );
    });
}

#[gpui_kit::test]
async fn composer_popovers_anchor_directly_above_their_triggers(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    draw_and_settle(&mut vcx);

    // 1. 点击 `+` 按钮：列表紧贴 `+` 按钮正上方左对齐展开，而非全宽横挂在输入框顶部。
    let plus_bounds = vcx
        .debug_bounds("comp-plus")
        .expect("主视图应渲染输入框 + 按钮");
    vcx.simulate_click(plus_bounds.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let plus_popup = vcx
        .debug_bounds("comp-plus-popup")
        .expect("点击 + 后应展开 comp-plus-popup");
    assert_popover_above(plus_popup, plus_bounds, "+ 菜单");
    assert!(
        (plus_popup.left() - plus_bounds.left()).abs() <= px(8.0),
        "+ 菜单应左对齐触发按钮: plus_popup={plus_popup:?}, plus_bounds={plus_bounds:?}"
    );
    assert!(plus_popup.size.width <= px(220.0));

    // 2. 直接点击权限选择器：关闭 `+` 菜单，并在权限按钮正上方展开 picker 弹窗。
    let perm_bounds = vcx
        .debug_bounds("pick-perm")
        .expect("主视图底栏应渲染权限选择按钮");
    vcx.simulate_click(perm_bounds.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    assert!(
        vcx.debug_bounds("comp-plus-popup").is_none(),
        "切换到权限选择器后应关闭 + 菜单"
    );
    let perm_popup = vcx
        .debug_bounds("composer-picker-popup")
        .expect("点击 pick-perm 后应展开选择面板");
    assert_popover_above(perm_popup, perm_bounds, "权限选择列表");
    assert!(
        (perm_popup.left() - perm_bounds.left()).abs() <= px(16.0),
        "权限选择列表应左对齐按钮: perm_popup={perm_popup:?}, perm_bounds={perm_bounds:?}"
    );

    // 3. 在权限列表已打开时直接点击模型选择器：平滑切换并锚定到模型按钮正上方。
    let model_bounds = vcx
        .debug_bounds("pick-model")
        .expect("主视图底栏应渲染模型选择按钮");
    vcx.simulate_click(model_bounds.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let model_popup = vcx
        .debug_bounds("composer-picker-popup")
        .expect("点击 pick-model 后应锚定模型选择列表");
    assert_popover_above(model_popup, model_bounds, "模型选择列表");
    assert!(
        (model_popup.right() - model_bounds.right()).abs() <= px(24.0),
        "模型选择列表应右对齐触发按钮: model_popup={model_popup:?}, model_bounds={model_bounds:?}"
    );

    // 4. 再次点击模型按钮应收起弹出列表。
    vcx.simulate_click(model_bounds.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    assert!(
        vcx.debug_bounds("composer-picker-popup").is_none(),
        "再次点击 pick-model 应收起选择列表"
    );
}

#[gpui_kit::test]
async fn settings_memory_tab_refreshes_without_tokio_panic(cx: &mut TestAppContext) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    let host = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().clone());

    // 打开设置页并真实点击左侧「记忆」导航项（set-nav-memory）。
    vcx.update(|_, cx| NavController::open_settings_tab("general", cx));
    draw_and_settle(&mut vcx);

    let mem_nav = vcx
        .debug_bounds("set-nav-memory")
        .expect("设置页左侧导航应渲染记忆入口");
    vcx.simulate_click(mem_nav.center(), Modifiers::default());

    // 交替驱动 GPUI 前台与 Tokio current_thread 运行时，确保 `MemoryPageView::refresh`
    // 内的 `list_memory` 与 `list_note_sessions` 异步阶段全部真正执行完成而不崩溃。
    for _ in 0..8 {
        draw_and_settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        });
        vcx.run_until_parked();
    }

    // 顺带切换到「会话笔记」与「新增记忆」子视图绘制帧，并遍历其余设置分页验证均不 panic。
    let notes_btn = vcx
        .debug_bounds("mem-f-notes")
        .expect("记忆页应渲染会话笔记分页按钮");
    vcx.simulate_click(notes_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let add_btn = vcx
        .debug_bounds("mem-add-toggle")
        .expect("记忆页应渲染新增记忆开关按钮");
    vcx.simulate_click(add_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    // 确认独立拆分后的「子智能体 / 自动化」始终展示，而插件专属的「知识库 / 远程接入」在未安装启用前默认隐藏。
    for expected_nav in ["set-nav-agents", "set-nav-automation"] {
        assert!(
            vcx.debug_bounds(expected_nav).is_some(),
            "设置左侧栏应包含独立导航项 {expected_nav}"
        );
    }
    for hidden_nav in ["set-nav-kms", "set-nav-remote"] {
        assert!(
            vcx.debug_bounds(hidden_nav).is_none(),
            "未安装启用对应插件时设置左侧栏不应展示 {hidden_nav}"
        );
    }

    // 启用 kms 与 remote-connect 插件后，验证两项设置导航显现且全部右侧分页（含 kms-scroll）占满底边。
    let _plugin_permit = host
        .block_on(crate::ui::tests::REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire plugin env permit");
    let kms_tmp = tempfile::tempdir().unwrap();
    let kms_src = kms_tmp.path().join("kms");
    std::fs::create_dir_all(&kms_src).unwrap();
    std::fs::write(
        kms_src.join("plugin.toml"),
        "name = \"kms\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    struct Wave2KmsCleanup(
        crate::app::HostRuntime,
        #[allow(dead_code)] tempfile::TempDir,
    );
    impl Drop for Wave2KmsCleanup {
        fn drop(&mut self) {
            let a = self.0.agent.clone();
            self.0.block_on(async move {
                let _ = zhuye_desktop_host::services::plugins::toggle_plugin(
                    &a,
                    "kms@inline".into(),
                    false,
                )
                .await;
                let _ = zhuye_desktop_host::services::plugins::uninstall_plugin(
                    &a,
                    "kms@inline",
                    zhuye_desktop_host::services::plugins::PluginScope::User,
                )
                .await;
            });
        }
    }
    let _kms_cleanup = Wave2KmsCleanup(host.clone(), kms_tmp);
    host.block_on(
        zhuye_desktop_host::services::plugins::install_plugin_archive(
            &host.agent,
            &kms_src,
            "inline",
            zhuye_desktop_host::services::plugins::PluginScope::User,
            true,
        ),
    )
    .expect("install and enable kms plugin");
    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&host.agent);
    vcx.update(|_, cx| crate::ui::nav::ShellActions::sync_active_plugins(cx));
    draw_and_settle(&mut vcx);

    for expected_nav in [
        "set-nav-agents",
        "set-nav-automation",
        "set-nav-kms",
        "set-nav-remote",
    ] {
        assert!(
            vcx.debug_bounds(expected_nav).is_some(),
            "启用对应插件后设置左侧栏应包含导航项 {expected_nav}"
        );
    }

    let page_bounds = vcx
        .debug_bounds("zhuye-settings-page")
        .expect("设置主容器应存在边界");

    for tab in [
        "appearance",
        "groups",
        "personalization",
        "behavior",
        "agents",
        "automation",
        "kms",
        "remote",
        "plugins",
        "mcp",
        "skills",
        "hooks",
        "usage",
        "advanced",
    ] {
        vcx.update(|_, cx| NavController::open_settings_tab(tab, cx));
        draw_and_settle(&mut vcx);
        host.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        });
        vcx.run_until_parked();

        // 验证技能/插件/MCP/钩子等列表容器占满右侧设置窗格高度（不再受 520px/540px 上限截断）。
        let scroll_id = match tab {
            "plugins" | "skills" => Some("mkt-scroll"),
            "mcp" => Some("mcp-scroll"),
            "hooks" => Some("hooks-scroll"),
            "memory" => Some("mem-scroll"),
            "usage" => Some("usage-scroll"),
            "kms" => Some("kms-scroll"),
            _ => None,
        };
        if let Some(sid) = scroll_id
            && let Some(sb) = vcx.debug_bounds(sid)
        {
            assert!(
                sb.bottom() >= page_bounds.bottom() - px(48.0),
                "设置分页 `{tab}` 的滚动列表 `{sid}` 应占满右侧窗口底边: {sb:?} vs {page_bounds:?}"
            );
        }
    }
}
