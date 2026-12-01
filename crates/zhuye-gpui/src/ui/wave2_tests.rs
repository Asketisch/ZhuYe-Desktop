//! Wave 2 工作台、设置中心与知识扩展路由的无头 GPUI 行为测试。

use gpui_kit::TestAppContext;
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;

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
