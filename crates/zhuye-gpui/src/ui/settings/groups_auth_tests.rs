//! 供应商详情页浏览器授权入口、GitHub Copilot 预设与多账号凭据池 UI 集成测试。

use std::collections::BTreeMap;

use gpui_kit::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use zhuye_desktop_host::services::auth::{
    AuthMethodKind, AuthorizedCredentialWrite, auth_methods_for_group,
    commit_authorized_credentials,
};
use zhuye_desktop_host::services::config;
use zhuye_desktop_host::services::models::ApiFormat;
use zhuye_secrets::{OAuthSecretKind, OAuthSecretPayload, format_secret_uri};

use crate::i18n::{I18nState, Locale};
use crate::stores::ShellUiHandle;
use crate::ui::HarnessAppShell;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::settings::groups_auth_modal::open_provider_auth_dialog;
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
async fn zhipu_auth_bar_and_multi_account_credentials_pool_render_and_switch(
    cx: &mut TestAppContext,
) {
    let (_shell, mut vcx, groups_ent) = open_groups_tab(cx);

    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.promo_slots.clear();
            g.adding_provider = true;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    let zhipu_card = vcx
        .debug_bounds("grp-preset-zhipu")
        .expect("智谱预设卡应渲染");
    vcx.simulate_click(zhipu_card.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);

    // 验证详情页渲染智谱双站点网页授权按钮
    assert!(
        vcx.debug_bounds("grp-auth-btn-zhipu-bigmodel").is_some(),
        "国内站网页授权按钮应渲染"
    );
    assert!(
        vcx.debug_bounds("grp-auth-btn-zhipu-zai").is_some(),
        "海外站网页授权按钮应渲染"
    );

    // 写入多条已授权凭据并验证凭据池面板与重载
    let host = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().clone());
    let gid = vcx.read(|cx| groups_ent.read(cx).selected_id.clone().unwrap());

    let writes = vec![
        AuthorizedCredentialWrite {
            label: "user@zhipu.cn".into(),
            api_key: "personal.sec".into(),
            base_url: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
            endpoint: Some("openai"),
            responses_api: None,
            model: None,
            auth_mode: None,
            quota: None,
            extra_headers: BTreeMap::new(),
            oauth_secret: None,
            group_base_url_override: None,
        },
        AuthorizedCredentialWrite {
            label: "user@zhipu.cn · 核心团队".into(),
            api_key: "team.sec".into(),
            base_url: Some("https://open.bigmodel.cn/api/coding/paas/v4".into()),
            endpoint: Some("openai"),
            responses_api: None,
            model: None,
            auth_mode: None,
            quota: None,
            extra_headers: BTreeMap::from([("Bigmodel-Organization".into(), "org-1".into())]),
            oauth_secret: None,
            group_base_url_override: None,
        },
    ];
    host.block_on(async {
        commit_authorized_credentials(&host.agent, &gid, None, &writes, true)
            .await
            .expect("commit multi credentials");
    });

    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.reload_from_host(window, cx);
        });
    });
    draw_and_settle(&mut vcx);

    assert!(vcx.debug_bounds("grp-cred-pool").is_some());
    assert!(vcx.debug_bounds("grp-cred-row-0").is_some());
    assert!(vcx.debug_bounds("grp-cred-row-1").is_some());

    // 填充多个模型后验证：即使有网页登录区 + 多账号凭据池，右侧详情仍可整体顺滑滚到底部模型
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            if let Some(meta) = g.catalog.providers.get_mut(&gid) {
                meta.models = (0..18)
                    .map(|idx| {
                        zhuye_desktop_host::services::models::ConfiguredModelEntry::from_model_id(
                            format!("glm-test-{idx}"),
                            false,
                        )
                    })
                    .collect();
            }
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);
    let cred_before = vcx
        .debug_bounds("grp-cred-pool")
        .expect("多账号凭据池应已挂载");
    let scroll_area = vcx
        .debug_bounds("grp-detail-scroll")
        .expect("右侧详情滚动容器应已挂载");
    vcx.simulate_event(ScrollEvent {
        position: scroll_area.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-360.0))),
        ..Default::default()
    });
    draw_and_settle(&mut vcx);
    let cred_after = vcx.debug_bounds("grp-cred-pool").unwrap();
    assert!(
        cred_after.origin.y < cred_before.origin.y,
        "在多账号凭据池与网页登录区块上方滚动时，右侧详情面板必须能够垂直滚动"
    );

    let (loaded, _) = config::load_config_and_catalog(&host.agent);
    let grp = loaded.model_group.iter().find(|g| g.id == gid).unwrap();
    assert_eq!(grp.credentials.len(), 2);
    assert_eq!(auth_methods_for_group(grp, None, None).len(), 2);

    // 验证添加 GitHub Copilot 预设并渲染 OAuth 凭据条 + 打开授权弹窗
    vcx.update(|_, cx| {
        groups_ent.update(cx, |g, cx| {
            g.adding_provider = true;
            cx.notify();
        });
    });
    draw_and_settle(&mut vcx);

    let copilot_card = vcx
        .debug_bounds("grp-preset-github-copilot")
        .expect("GitHub Copilot 预设卡应渲染");
    vcx.simulate_click(copilot_card.center(), Modifiers::default());
    drive_persist_and_settle(&mut vcx, &groups_ent);

    let cp_gid = vcx.read(|cx| groups_ent.read(cx).selected_id.clone().unwrap());
    let cp_fmt = vcx.read(|cx| groups_ent.read(cx).api_format);
    assert_eq!(cp_fmt, ApiFormat::OpenAiChat);

    let cp_key = "oauth/copilot/ui-test".to_string();
    let cp_write = AuthorizedCredentialWrite {
        label: "octocat".into(),
        api_key: format_secret_uri(&cp_key),
        base_url: Some("https://api.githubcopilot.com".into()),
        endpoint: Some("openai"),
        responses_api: Some(false),
        model: None,
        auth_mode: Some("oauth_copilot".into()),
        quota: None,
        extra_headers: BTreeMap::new(),
        oauth_secret: Some((
            cp_key,
            OAuthSecretPayload {
                kind: OAuthSecretKind::GitHubCopilot,
                access_token: "ghu_secret_do_not_expose".into(),
                refresh_token: None,
                id_token: None,
                expires_at_unix: None,
                client_id: None,
                host_id: Some("github.com".into()),
                account_id: Some("octocat".into()),
                label: Some("octocat".into()),
                plan: Some("GitHub Copilot".into()),
                scopes: vec![],
                endpoints: BTreeMap::new(),
                extra: BTreeMap::new(),
            },
        )),
        group_base_url_override: None,
    };
    host.block_on(async {
        commit_authorized_credentials(&host.agent, &cp_gid, None, &[cp_write], true)
            .await
            .expect("commit copilot");
    });

    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| {
            g.reload_from_host(window, cx);
        });
    });
    draw_and_settle(&mut vcx);
    assert!(vcx.debug_bounds("grp-cred-row-0").is_some());
    assert!(vcx.debug_bounds("grp-auth-btn-github-copilot").is_some());

    // 打开授权弹窗（OpenRouter PKCE 仅启本地回环监听、不发外网请求）并立即关闭，验证生命周期无泄漏
    let opt = zhuye_desktop_host::services::auth::AuthMethodOption {
        id: "openrouter-pkce".into(),
        method: AuthMethodKind::OpenRouterPkce,
        title_zh: "OpenRouter 网页授权",
        title_en: "Sign in with OpenRouter",
        supports_custom_host: false,
    };
    vcx.update(|window, cx| {
        open_provider_auth_dialog(groups_ent.clone(), gid.clone(), None, opt, window, cx);
    });
    draw_and_settle(&mut vcx);
    assert!(vcx.debug_bounds("auth-modal-body").is_some());
    vcx.update(|window, cx| {
        use gpui_kit::component::WindowExt as _;
        window.close_dialog(cx);
    });
    draw_and_settle(&mut vcx);

    // 验证新建 Cursor 预设卡片（使用 CursorConnect 格式与浏览器授权入口）
    vcx.update(|window, cx| {
        groups_ent.update(cx, |g, cx| g.create_from_family("cursor", window, cx));
    });
    drive_persist_and_settle(&mut vcx, &groups_ent);
    assert_eq!(
        vcx.read(|cx| groups_ent.read(cx).api_format),
        ApiFormat::CursorConnect
    );
    assert!(vcx.debug_bounds("grp-auth-btn-cursor-browser").is_some());
    vcx.read(|cx| {
        let g = groups_ent.read(cx);
        let ctx = g.current_provider_ctx(cx);
        assert_eq!(ctx.group_id, g.selected_id);
        assert_eq!(ctx.format, ApiFormat::CursorConnect);
    });
}
