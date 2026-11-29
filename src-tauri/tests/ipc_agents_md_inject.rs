//! 能力覆盖层 · 个性化提示词注入（真后端 + 真 AgentThread + 本地 mock LLM）。
//!
//! 验证设置页「个性化」写入的用户级指令（`<数据目录>/AGENTS.md`）**真的
//! 进了模型上下文** —— 而不只是落盘：
//!
//! 1. 保存个性化文本 → 提交一轮 → 断言首个 `/v1/messages` 请求体含
//!    `## Project Instructions` 段头与个性化正文（经 app-core 的
//!    `AgentsMdHook` → `zhuye_prompt::append_agents_md_section`）；
//! 2. 用户级 + 项目级 AGENTS.md 合并（用户级在前、项目级在后，`---` 分隔）；
//! 3. **每会话只注一次** —— 第二轮请求不再带该段（hook 的 `AtomicBool`
//!    语义,不随轮次堆叠）。
//!
//! 三条断言必须在**同一 thread 的首轮**里一起看：hook 实例随 thread
//! 生命周期,首轮注入后即失效。因此本文件是**单个 #[test] 顺序执行**
//! （同 `ipc_mock_provider.rs` 的场景约定）。

mod common;

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// 注入探针标记 —— 个性化正文里的独特串,断言它出现在 LLM 请求体中。
const PROBE: &str = "zhuye-personalization-probe-9c1d";

/// 项目级探针（工作区 AGENTS.md）。
const PROJECT_PROBE: &str = "zhuye-project-agents-probe-4b7a";

/// mock 网关 + 其 runtime。
struct World {
    server: MockServer,
    rt: &'static tokio::runtime::Runtime,
}

static WORLD: OnceLock<Mutex<World>> = OnceLock::new();

/// 幂等初始化:起 mock 网关 → 写配置 → 装 AgentThread。
fn world() -> MutexGuard<'static, World> {
    let cell = WORLD.get_or_init(|| {
        let rt: &'static tokio::runtime::Runtime = Box::leak(Box::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("build mock-server runtime"),
        ));
        let server = rt.block_on(async {
            let server = MockServer::start().await;
            // 任何请求都回一段固定文本 —— 本测试只关心**请求体**。
            server
                .register(
                    Mock::given(method("POST"))
                        .and(path("/v1/messages"))
                        .respond_with(
                            ResponseTemplate::new(200).set_body_raw(
                                concat!(
                                    "event: message_start\n",
                                    "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_md\",\"model\":\"claude-mock\",\"usage\":{\"input_tokens\":10}}}\n\n",
                                    "event: content_block_start\n",
                                    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
                                    "event: content_block_delta\n",
                                    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"ok\"}}\n\n",
                                    "event: content_block_stop\n",
                                    "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
                                    "event: message_delta\n",
                                    "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":3}}\n\n",
                                    "event: message_stop\n",
                                    "data: {\"type\":\"message_stop\"}\n\n"
                                )
                                .to_string(),
                                "text/event-stream",
                            ),
                        ),
                )
                .await;
            server
        });

        // 配置:默认 agents_md 开关(缺省开);关掉内置 hook 以免其他注入
        // 干扰断言(环境块仍开 —— 断言只针对 `## Project Instructions`)。
        let config = format!(
            "# 个性化注入全链路配置\n[active]\nprovider = \"anthropic\"\n\n[anthropic]\napi_key = \"test-key\"\nbase_url = \"{}\"\nmodel = \"claude-mock\"\n\n[hooks]\nenabled = []\n",
            server.uri()
        );
        common::set_config_before_install(&config);
        drop(common::harness());
        Mutex::new(World { server, rt })
    });
    cell.lock().unwrap_or_else(|e| e.into_inner())
}

/// 收到的 `/v1/messages` 请求体（字符串）。
fn request_bodies(w: &World) -> Vec<String> {
    w.rt.block_on(w.server.received_requests())
        .unwrap_or_default()
        .into_iter()
        .filter(|r| r.url.path() == "/v1/messages")
        .map(|r| String::from_utf8_lossy(&r.body).to_string())
        .collect()
}

/// 提交一轮;等到 mock server 收到**至少** `min_requests` 个请求为止。
fn submit_and_await(
    w: &World,
    submission_id: &str,
    text: &str,
    min_requests: usize,
) -> Vec<String> {
    common::invoke_ok(
        "zhuye_submit",
        json!({
            "submission": {
                "id": submission_id,
                "op": { "type": "user_input", "items": [{ "type": "text", "text": text }] },
            }
        }),
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    let mut bodies = Vec::new();
    while std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        bodies = request_bodies(w);
        if bodies.len() >= min_requests {
            break;
        }
    }
    bodies
}

/// 用户级 AGENTS.md 路径（`<数据目录>/AGENTS.md`,与设置页「个性化」同源）。
fn user_agents_md_path() -> std::path::PathBuf {
    zhuye_config::data_path_or_relative(&[]).join("AGENTS.md")
}

// ============================================================================
// 场景（单个 #[test] 顺序执行 —— 首轮注入 / 合并顺序 / 不重复注入）
// ============================================================================

#[test]
fn personalization_is_injected_once_into_the_first_turn() {
    let w = world();

    // —— 前置:项目级 AGENTS.md（工作区根）+ 设置页「个性化」写入 ——
    let workspace = common::current_workspace();
    std::fs::write(
        std::path::Path::new(&workspace).join("AGENTS.md"),
        format!("project rules: {PROJECT_PROBE}\n"),
    )
    .expect("write workspace AGENTS.md");
    common::invoke_ok(
        "zhuye_save_user_instructions",
        json!({ "content": format!("# 个性化\n\n{PROBE}: 回复使用中文。\n") }),
    );
    assert!(
        user_agents_md_path().exists(),
        "个性化应落在 <数据目录>/AGENTS.md,实际路径:{}",
        user_agents_md_path().display()
    );

    // —— 第一轮:注入断言 ——
    let bodies = submit_and_await(&w, "md-inject-sub-1", "hello", 1);
    assert!(
        !bodies.is_empty(),
        "没有收到 /v1/messages 请求 —— 提交链路未打通"
    );
    let first = &bodies[0];
    assert!(
        first.contains("## Project Instructions"),
        "首轮请求体缺 `## Project Instructions` 段头: {first}"
    );
    assert!(
        first.contains(PROBE),
        "首轮请求体缺个性化正文({PROBE}): {first}"
    );
    assert!(
        first.contains(PROJECT_PROBE),
        "首轮请求体缺项目级正文({PROJECT_PROBE}): {first}"
    );
    // 合并顺序:用户级在前、项目级在后。
    let user_at = first.find(PROBE).expect("用户级正文缺失");
    let project_at = first.find(PROJECT_PROBE).expect("项目级正文缺失");
    assert!(
        user_at < project_at,
        "合并顺序应为用户级在前、项目级在后(user@{user_at} project@{project_at})"
    );

    // —— 第二轮:不再注入（hook 每 thread 只注一次,不随轮次堆叠）——
    let bodies2 = submit_and_await(&w, "md-inject-sub-2", "hello again", bodies.len() + 1);
    assert!(
        bodies2.len() > bodies.len(),
        "第二轮请求未发出 —— 提交链路异常"
    );
    let second = &bodies2[bodies.len()];
    assert!(
        !second.contains("## Project Instructions"),
        "第二轮不应重复注入个性化段: {second}"
    );
}
