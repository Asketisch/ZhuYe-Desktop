//! MCP Elicitation 表单回执组装（单测）与接管面板的无头渲染 / 交互测试。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use serde_json::{Value, json};
use zhuye_protocol::event_msg::McpElicitationEvent;
use zhuye_protocol::{
    Event, EventMsg, McpElicitationField, McpElicitationFieldKind, McpElicitationKind,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::ui::conversation::takeover_elicitation::{FieldValue, FormError, build_form_content};
use crate::ui::conversation::takeovers::TakeoversView;
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn field(name: &str, required: bool, kind: McpElicitationFieldKind) -> McpElicitationField {
    McpElicitationField {
        name: name.into(),
        title: None,
        description: None,
        required,
        kind,
    }
}

fn text(name: &str, required: bool) -> McpElicitationField {
    field(
        name,
        required,
        McpElicitationFieldKind::Text { secret: false },
    )
}

fn values<'a>(pairs: Vec<(&'a str, FieldValue)>) -> BTreeMap<&'a str, FieldValue> {
    pairs.into_iter().collect()
}

/// 回执按服务端字段名键入，文本去首尾空白。
#[test]
fn content_is_keyed_by_schema_field_name() {
    let fields = vec![text("repo", true)];
    let content = build_form_content(
        &fields,
        &values(vec![("repo", FieldValue::Text("  zhuYe ".into()))]),
    )
    .expect("必填项已填");
    assert_eq!(Value::Object(content), json!({ "repo": "zhuYe" }));
}

/// 必填项缺失不放行；非必填留空则省略该键。
#[test]
fn required_missing_is_rejected_and_optional_empty_is_omitted() {
    let fields = vec![text("repo", true), text("note", false)];
    let only_note = values(vec![("note", FieldValue::Text(String::new()))]);
    assert!(matches!(
        build_form_content(&fields, &only_note),
        Err(FormError::MissingRequired)
    ));
    let content = build_form_content(
        &fields,
        &values(vec![
            ("repo", FieldValue::Text("a".into())),
            ("note", FieldValue::Text("  ".into())),
        ]),
    )
    .expect("必填项已填");
    assert_eq!(Value::Object(content), json!({ "repo": "a" }));
}

/// 数值按 `integer` 标记解析为整数或浮点；无法解析按数值非法拒绝。
#[test]
fn number_fields_are_typed_and_validated() {
    let number =
        |name: &str, integer: bool| field(name, true, McpElicitationFieldKind::Number { integer });
    let fields = vec![number("count", true), number("ratio", false)];
    let content = build_form_content(
        &fields,
        &values(vec![
            ("count", FieldValue::Text("42".into())),
            ("ratio", FieldValue::Text("0.5".into())),
        ]),
    )
    .expect("数值可解析");
    assert_eq!(Value::Object(content), json!({ "count": 42, "ratio": 0.5 }));

    let bad = values(vec![
        ("count", FieldValue::Text("abc".into())),
        ("ratio", FieldValue::Text(String::new())),
    ]);
    assert!(matches!(
        build_form_content(&fields, &bad),
        Err(FormError::InvalidNumber)
    ));
    // 非有限值同样无法成为 JSON 数值。
    let infinite = values(vec![
        ("count", FieldValue::Text("1".into())),
        ("ratio", FieldValue::Text("inf".into())),
    ]);
    assert!(matches!(
        build_form_content(&fields, &infinite),
        Err(FormError::InvalidNumber)
    ));
}

/// 布尔恒回传；枚举按声明顺序回传，多选为数组、单选为字符串。
#[test]
fn boolean_and_enum_fields_follow_schema_shape() {
    let bool_field = field("enabled", false, McpElicitationFieldKind::Boolean);
    let multi = field(
        "tags",
        false,
        McpElicitationFieldKind::Enum {
            options: vec!["a".into(), "b".into(), "c".into()],
            multi: true,
        },
    );
    let single = field(
        "pick",
        false,
        McpElicitationFieldKind::Enum {
            options: vec!["x".into(), "y".into()],
            multi: false,
        },
    );
    let fields = vec![bool_field, multi, single];
    let selected: BTreeSet<String> = ["c".into(), "a".into(), "stray".into()]
        .into_iter()
        .collect();
    let content = build_form_content(
        &fields,
        &values(vec![
            ("enabled", FieldValue::Bool(false)),
            ("tags", FieldValue::Selected(selected)),
            (
                "pick",
                FieldValue::Selected(["y".into()].into_iter().collect()),
            ),
        ]),
    )
    .expect("均非必填");
    assert_eq!(
        Value::Object(content),
        json!({ "enabled": false, "tags": ["a", "c"], "pick": "y" })
    );
}

/// 输入形态与字段类型不符时按未填处理：非必填省略，必填按缺失拒绝。
#[test]
fn mismatched_input_shape_counts_as_unfilled() {
    let optional = vec![text("repo", false)];
    let content = build_form_content(&optional, &values(vec![("repo", FieldValue::Bool(true))]))
        .expect("非必填可省略");
    assert!(content.is_empty());

    let required = vec![text("repo", true)];
    assert!(matches!(
        build_form_content(&required, &values(vec![("repo", FieldValue::Bool(true))])),
        Err(FormError::MissingRequired)
    ));
}

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在 {id}"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

/// 直接写入第 `idx` 个文本 / 数值输入框（按字段声明序）。
fn set_input(
    vcx: &mut VisualTestContext,
    takeovers: &gpui_kit::Entity<TakeoversView>,
    idx: usize,
    text: &str,
) {
    vcx.update(|window, cx| {
        takeovers.update(cx, |view, cx| {
            view.elicit_inputs[idx].update(cx, |state, cx| state.set_value(text, window, cx));
        });
    });
    settle(vcx);
}

struct Panel {
    vcx: VisualTestContext,
    store: gpui_kit::Entity<crate::stores::AgentStore>,
    takeovers: gpui_kit::Entity<TakeoversView>,
    /// 已发出的请求数:每条请求用独立 id(引擎侧为 uuid,不会复用)。
    requests: usize,
}

impl Panel {
    fn pending_len(&self) -> usize {
        self.vcx
            .read(|cx| self.store.read(cx).state().pending_elicitations().len())
    }

    fn error(&self) -> Option<FormError> {
        self.vcx.read(|cx| self.takeovers.read(cx).elicit_error)
    }

    /// 把一条 Elicitation 请求经真实事件通路灌进状态库。
    fn request(&mut self, kind: McpElicitationKind) {
        self.requests += 1;
        let request_id = format!("elicit-req-{}", self.requests);
        let agent = self.vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
        self.vcx.update(|_, cx| {
            self.store.update(cx, |store, cx| {
                store.ingest_foreground_batch(
                    &[Event::new(
                        "elicit-ev",
                        EventMsg::McpElicitation(McpElicitationEvent {
                            request_id,
                            server: "fsx".into(),
                            message: "请补充".into(),
                            kind,
                        }),
                    )],
                    false,
                    &agent,
                    cx,
                );
            });
        });
        settle(&mut self.vcx);
    }
}

fn open_chat(cx: &mut TestAppContext) -> Panel {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
    });
    settle(&mut vcx);
    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let takeovers = vcx.read(|cx| shell.read(cx).chat.read(cx).takeovers.clone());
    Panel {
        vcx,
        store,
        takeovers,
        requests: 0,
    }
}

/// 表单面板按 schema 逐字段渲染：必填缺失 / 数值非法时不放行并给出对应
/// 提示；补齐后控件状态映射为按字段名键入的回执，提交即摘除挂起条目。
#[gpui_kit::test]
async fn form_panel_validates_then_submits_schema_keyed_content(cx: &mut TestAppContext) {
    let mut panel = open_chat(cx);
    let fields = vec![
        text("repo", true),
        field(
            "count",
            false,
            McpElicitationFieldKind::Number { integer: true },
        ),
        field("verbose", false, McpElicitationFieldKind::Boolean),
        field(
            "mode",
            false,
            McpElicitationFieldKind::Enum {
                options: vec!["fast".into(), "slow".into()],
                multi: false,
            },
        ),
    ];
    panel.request(McpElicitationKind::Form {
        fields: fields.clone(),
    });
    assert_eq!(panel.pending_len(), 1);
    // 布尔开关与每个枚举候选各有独立控件。
    for id in [
        "elicit-accept",
        "elicit-decline",
        "elicit-2",
        "elicit-3-0",
        "elicit-3-1",
    ] {
        assert!(panel.vcx.debug_bounds(id).is_some(), "应渲染 {id}");
    }
    assert!(
        panel.vcx.debug_bounds("elicit-error").is_none(),
        "未提交前不显示校验提示"
    );

    // 必填项为空：不放行，面板保留并提示。
    click(&mut panel.vcx, "elicit-accept");
    assert_eq!(panel.pending_len(), 1, "必填缺失不得提交");
    assert_eq!(panel.error(), Some(FormError::MissingRequired));
    assert!(panel.vcx.debug_bounds("elicit-error").is_some());

    // 数值非法：提示切换为数值格式。
    set_input(&mut panel.vcx, &panel.takeovers, 0, "zhuYe");
    set_input(&mut panel.vcx, &panel.takeovers, 1, "abc");
    click(&mut panel.vcx, "elicit-accept");
    assert_eq!(panel.pending_len(), 1, "数值非法不得提交");
    assert_eq!(panel.error(), Some(FormError::InvalidNumber));

    // 补齐：控件状态映射为按字段名键入的回执。
    set_input(&mut panel.vcx, &panel.takeovers, 1, "42");
    click(&mut panel.vcx, "elicit-2");
    click(&mut panel.vcx, "elicit-3-1");
    let typed = panel
        .vcx
        .read(|cx| panel.takeovers.read(cx).elicitation_values(&fields, cx));
    let content = build_form_content(&fields, &typed).expect("校验通过");
    assert_eq!(
        Value::Object(content),
        json!({ "repo": "zhuYe", "count": 42, "verbose": true, "mode": "slow" })
    );

    click(&mut panel.vcx, "elicit-accept");
    assert_eq!(panel.pending_len(), 0, "提交后摘除挂起条目");
    assert!(
        panel.vcx.debug_bounds("elicit-accept").is_none(),
        "面板收起"
    );
}

/// URL 模式给出打开链接 / 完成 / 拒绝三个入口，「完成」即收起；表单模式下
/// 「拒绝」不受必填校验阻拦。
#[gpui_kit::test]
async fn url_panel_confirms_without_content_and_decline_skips_validation(cx: &mut TestAppContext) {
    let mut panel = open_chat(cx);
    panel.request(McpElicitationKind::Link {
        url: "https://example.invalid/auth".into(),
    });
    for id in ["elicit-open", "elicit-accept", "elicit-decline"] {
        assert!(panel.vcx.debug_bounds(id).is_some(), "应渲染 {id}");
    }
    click(&mut panel.vcx, "elicit-accept");
    assert_eq!(panel.pending_len(), 0, "URL 模式确认后收起");

    panel.request(McpElicitationKind::Form {
        fields: vec![text("repo", true)],
    });
    assert_eq!(panel.pending_len(), 1);
    click(&mut panel.vcx, "elicit-decline");
    assert_eq!(panel.pending_len(), 0, "拒绝不受必填校验阻拦");
    assert!(panel.vcx.debug_bounds("elicit-accept").is_none());
}

/// 工具审批支持内联编辑参数：合法 JSON 可经 `takeover-approve-edited` 提交并摘除挂起审批，
/// 非法 JSON 在本地提示错误且不误放行。
#[gpui_kit::test]
async fn approval_inline_edit_args_validates_json_then_submits_edited(cx: &mut TestAppContext) {
    use zhuye_protocol::RiskLevel;
    use zhuye_protocol::event_msg::{ApprovalKind, ApprovalRequestEvent};

    let mut panel = open_chat(cx);
    let agent = panel
        .vcx
        .read(|cx| cx.global::<HostRuntime>().agent.clone());
    panel.vcx.update(|_, cx| {
        panel.store.update(cx, |store, cx| {
            store.ingest_foreground_batch(
                &[Event::new(
                    "ap-edit-1",
                    EventMsg::ApprovalRequest(ApprovalRequestEvent {
                        request_id: "ap-edit-req-1".into(),
                        kind: ApprovalKind::Tool {
                            tool_name: "bash".into(),
                            args: json!({ "command": "ls -la" }),
                        },
                        risk: RiskLevel::Medium,
                        source_role: None,
                        source_session_id: None,
                    }),
                )],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut panel.vcx);

    click(&mut panel.vcx, "takeover-edit-args");
    assert!(
        panel.vcx.debug_bounds("takeover-approve-edited").is_some(),
        "进入参数编辑态后应渲染应用修订并批准按钮"
    );

    // 非法 JSON 拦截并报错
    panel.vcx.update(|window, cx| {
        panel.takeovers.update(cx, |view, cx| {
            view.approval_args_editor
                .update(cx, |st, cx| st.set_value("{bad-json", window, cx));
        });
    });
    settle(&mut panel.vcx);
    click(&mut panel.vcx, "takeover-approve-edited");
    assert!(
        panel
            .vcx
            .read(|cx| panel.takeovers.read(cx).approval_edit_error.is_some()),
        "非法 JSON 应展示编辑校验错误"
    );
    assert_eq!(
        panel
            .vcx
            .read(|cx| panel.store.read(cx).state().pending_approvals().len()),
        1
    );

    // 写入合法修订参数并批准
    panel.vcx.update(|window, cx| {
        panel.takeovers.update(cx, |view, cx| {
            view.approval_args_editor.update(cx, |st, cx| {
                st.set_value("{\"command\": \"ls -1\"}", window, cx);
            });
        });
    });
    settle(&mut panel.vcx);
    click(&mut panel.vcx, "takeover-approve-edited");
    assert_eq!(
        panel
            .vcx
            .read(|cx| panel.store.read(cx).state().pending_approvals().len()),
        0,
        "提交 ApproveEdited 后应清空挂起审批"
    );
}
