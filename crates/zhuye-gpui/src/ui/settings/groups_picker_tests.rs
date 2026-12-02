//! 添加模型远端拉取回填与 Composer 底栏新模型可选中回归测试。

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui_kit::{
    AppContext as _, Entity, IntoElement, Modifiers, ParentElement as _, Render, TestAppContext,
    VisualTestContext, div,
};
use zhuye_config::ZhuyeConfig;
use zhuye_config::schema::ModelGroupSection;
use zhuye_desktop_host::services;
use zhuye_desktop_host::services::models::catalog_store::{
    ConfiguredModelEntry, ModelProvidersUiCatalog, ProviderUiMeta,
};
use zhuye_desktop_host::services::models::{ApiFormat, ProviderModelInfo};

use crate::app::HostRuntime;
use crate::ui::nav::NavController;
use crate::ui::settings::model_dialog::render_fetched_models_for_test;
use crate::ui::settings::model_dialog::state::{ModelDialogState, ProviderEndpointCtx};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn drive_host_tokio(vcx: &mut VisualTestContext, rounds: usize) {
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().tokio.clone());
    for _ in 0..rounds {
        settle(vcx);
        rt.block_on(async {
            tokio::time::sleep(Duration::from_millis(12)).await;
        });
        settle(vcx);
    }
}

fn spawn_models_http_stub(body: &'static str) -> (std::net::SocketAddr, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback stub");
    let addr = listener.local_addr().expect("stub local addr");
    let hit = Arc::new(AtomicBool::new(false));
    let hit_c = Arc::clone(&hit);
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            hit_c.store(true, Ordering::SeqCst);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });
    (addr, hit)
}

#[gpui_kit::test]
async fn model_dialog_fetches_provider_models_over_http_and_autofills_on_pick(
    cx: &mut TestAppContext,
) {
    let (addr, hit) = spawn_models_http_stub(
        r#"{"object":"list","data":[{"id":"gpt-4o","context_length":128000},{"id":"MiniMax-M2.5-highspeed"}]}"#,
    );
    let shell = boot_ui_harness(cx);
    let mut vcx = VisualTestContext::from_window(cx.windows()[0], cx);

    vcx.update(|_, cx| {
        let host = cx.global::<HostRuntime>().clone();
        let mut cfg = ZhuyeConfig::default();
        cfg.model_group.push(ModelGroupSection {
            id: "custom-openai".into(),
            label: Some("Custom OpenAI".into()),
            endpoint: "openai".into(),
            api_key: Some("sk-stub".into()),
            base_url: Some(format!("http://{addr}/v1")),
            model: Some("gpt-4o".into()),
            ..Default::default()
        });
        *host.agent.cfg().write() = cfg;
        NavController::open_settings_tab("groups", cx);
    });
    settle(&mut vcx);

    let groups = vcx.read(|cx| {
        shell
            .read(cx)
            .settings_view
            .as_ref()
            .expect("settings view mounted")
            .read(cx)
            .groups
            .clone()
    });
    vcx.update(|window, cx| {
        groups.update(cx, |g, cx| {
            g.reload_from_host(window, cx);
            g.select_group("custom-openai".to_string(), window, cx);
        });
    });
    settle(&mut vcx);

    let add_btn = vcx
        .debug_bounds("grp-add-model-btn")
        .expect("应渲染添加模型按钮");
    vcx.simulate_click(add_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let fetch_btn = vcx
        .debug_bounds("model-dlg-fetch-btn")
        .expect("弹窗内应渲染获取模型按钮");
    vcx.simulate_click(fetch_btn.center(), Modifiers::default());

    for _ in 0..25 {
        drive_host_tokio(&mut vcx, 1);
        if vcx.debug_bounds("model-dlg-fetched-row-1").is_some() {
            break;
        }
    }
    assert!(
        hit.load(Ordering::SeqCst),
        "弹窗获取按钮应真实请求提供方 /models"
    );

    let row1 = vcx
        .debug_bounds("model-dlg-fetched-row-1")
        .expect("获取后应渲染第二条远端模型候选");
    vcx.simulate_click(row1.center(), Modifiers::default());
    settle(&mut vcx);

    let save_btn = vcx
        .debug_bounds("model-dlg-save")
        .expect("弹窗应渲染保存按钮");
    vcx.simulate_click(save_btn.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let g = groups.read(cx);
        let entries = g
            .catalog
            .providers
            .get("custom-openai")
            .expect("custom-openai provider in catalog");
        assert!(
            entries
                .models
                .iter()
                .any(|m| m.id == "MiniMax-M2.5-highspeed"),
            "点选远端模型后保存，应写入所选模型: {:?}",
            entries.models
        );
    });
}

struct TestPickerHarness {
    state: Entity<ModelDialogState>,
}

impl Render for TestPickerHarness {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div().child(render_fetched_models_for_test(&self.state, cx))
    }
}

#[gpui_kit::test]
async fn model_dialog_fetched_filter_and_pick_autofills_window_output_vision_and_effort(
    cx: &mut TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let mut state_out = None;
    let (_root, mut vcx) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| {
            ModelDialogState::new_with_provider(
                None,
                Some(ProviderEndpointCtx {
                    base_url: "https://example.invalid/v1".into(),
                    api_key: "sk-test".into(),
                    format: ApiFormat::OpenAiChat,
                }),
                window,
                cx,
            )
        });
        state_out = Some(state.clone());
        let view = cx.new(|_| TestPickerHarness { state });
        gpui_kit::base::Root::new(view, window, cx)
    });
    let state = state_out.expect("dialog state");
    vcx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.set_fetched_models(
                vec![
                    ProviderModelInfo {
                        id: "basic-text".into(),
                        display_name: "Basic Text".into(),
                        supports_vision: Some(false),
                        is_free: Some(false),
                        context_window: Some(32_000),
                        max_output_tokens: Some(4_096),
                        supports_reasoning: Some(false),
                        effort_levels: None,
                    },
                    ProviderModelInfo {
                        id: "custom-vision-pro".into(),
                        display_name: "Custom Vision Pro".into(),
                        supports_vision: Some(true),
                        is_free: Some(true),
                        context_window: Some(256_000),
                        max_output_tokens: Some(32_000),
                        supports_reasoning: Some(true),
                        effort_levels: Some(vec!["low".into(), "high".into()]),
                    },
                ],
                cx,
            );
            s.in_model_filter
                .update(cx, |inp, cx| inp.set_value("vision-pro", window, cx));
        });
    });
    settle(&mut vcx);

    let filtered_row0 = vcx
        .debug_bounds("model-dlg-fetched-row-0")
        .expect("筛选后第 0 行应对应 custom-vision-pro");
    vcx.simulate_click(filtered_row0.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let s = state.read(cx);
        assert_eq!(s.in_model_id.read(cx).value(), "custom-vision-pro");
        assert_eq!(s.in_context_window.read(cx).value(), "256000");
        assert_eq!(s.in_max_output.read(cx).value(), "32000");
        assert!(s.input_image);
        assert_eq!(s.effort_levels, vec!["low".to_string(), "high".to_string()]);
    });
}

#[gpui_kit::test]
async fn newly_added_model_in_composer_picker_is_distinctly_clickable_and_selected(
    cx: &mut TestAppContext,
) {
    let temp = tempfile::tempdir().expect("tempdir");
    let cat_path = temp.path().join("model-providers-ui.json");

    let mut catalog = ModelProvidersUiCatalog::default();
    catalog.providers.insert(
        "minimax-m-cn".into(),
        ProviderUiMeta {
            enabled: true,
            preset_id: None,
            icon_key: None,
            models: vec![
                ConfiguredModelEntry::from_model_id("MiniMax-M2.5", true),
                ConfiguredModelEntry::from_model_id("MiniMax-M3", true),
            ],
        },
    );
    catalog.providers.insert(
        "openrouter".into(),
        ProviderUiMeta {
            enabled: true,
            preset_id: None,
            icon_key: None,
            models: vec![ConfiguredModelEntry::from_model_id(
                "Qwen/Qwen2.5-72B-Instruct",
                true,
            )],
        },
    );
    catalog.save_to(&cat_path).expect("save test catalog");

    let shell = boot_ui_harness(cx);
    let mut vcx = VisualTestContext::from_window(cx.windows()[0], cx);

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
        let host = cx.global::<HostRuntime>().clone();
        let mut cfg = ZhuyeConfig::default();
        cfg.active.group = Some("minimax-m-cn".into());
        cfg.model_group.push(ModelGroupSection {
            id: "minimax-m-cn".into(),
            label: Some("MiniMax".into()),
            endpoint: "minimax-cn".into(),
            api_key: Some("sk-mm".into()),
            model: Some("MiniMax-M2.5".into()),
            ..Default::default()
        });
        cfg.model_group.push(ModelGroupSection {
            id: "openrouter".into(),
            label: Some("OpenRouter".into()),
            endpoint: "openrouter".into(),
            api_key: Some("sk-or".into()),
            model: Some("Qwen/Qwen2.5-72B-Instruct".into()),
            ..Default::default()
        });
        *host.agent.cfg().write() = cfg;
        pickers.update(cx, |p, cx| {
            p.test_catalog_path = Some(cat_path.clone());
            p.refresh_all(cx);
        });
    });
    settle(&mut vcx);

    let pick_btn = vcx
        .debug_bounds("pick-model")
        .expect("应渲染底部模型选择胶囊");
    vcx.simulate_click(pick_btn.center(), Modifiers::default());
    settle(&mut vcx);

    let row0 = vcx
        .debug_bounds("mod-0-minimax-m-cn--MiniMax-M2.5")
        .expect("第 1 个模型行应有唯一 ElementId");
    let row1 = vcx
        .debug_bounds("mod-1-minimax-m-cn--MiniMax-M3")
        .expect("同一提供方新增的第 2 个模型应有独立可点击行");
    assert!(
        row1.origin.y > row0.origin.y,
        "两条模型行不能重迭于同一坐标: row0={row0:?}, row1={row1:?}"
    );

    vcx.simulate_click(row1.center(), Modifiers::default());
    drive_host_tokio(&mut vcx, 12);

    vcx.read(|cx| {
        let st = pickers.read(cx);
        assert_eq!(st.current_model_spec, "minimax-m-cn/MiniMax-M3");
        let agent = &cx.global::<HostRuntime>().agent;
        assert_eq!(
            services::config::agent_status(agent).model,
            "minimax-m-cn/MiniMax-M3"
        );
    });

    // 验证包含斜杠的模型 ID（如 Qwen/Qwen2.5-72B-Instruct）也可独立点击切换
    let pick_btn2 = vcx.debug_bounds("pick-model").expect("应渲染模型选择胶囊");
    vcx.simulate_click(pick_btn2.center(), Modifiers::default());
    settle(&mut vcx);
    let row2 = vcx
        .debug_bounds("mod-2-openrouter--Qwen/Qwen2.5-72B-Instruct")
        .expect("包含斜杠的模型 ID 应渲染为独立选项");
    vcx.simulate_click(row2.center(), Modifiers::default());
    drive_host_tokio(&mut vcx, 12);

    vcx.read(|cx| {
        let st = pickers.read(cx);
        assert_eq!(
            st.current_model_spec,
            "openrouter/Qwen/Qwen2.5-72B-Instruct"
        );
        assert_eq!(
            st.current_model_spec.split_once('/').map(|(_, m)| m),
            Some("Qwen/Qwen2.5-72B-Instruct")
        );
    });
}
