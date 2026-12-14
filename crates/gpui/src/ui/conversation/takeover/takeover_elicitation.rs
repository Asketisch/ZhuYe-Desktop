//! MCP Elicitation 接管面板：按服务端 schema 收集表单，或引导 URL 授权。
//!
//! 协议要求表单回执 `content` 必须是 `{字段名: 值}`（字段名由服务端 schema
//! 决定，引擎不做改名）；URL 模式的 `accept` 无需携带内容。本模块按
//! `McpElicitationKind` 逐字段渲染并组装回执（文本 / 数值 / 布尔 / 单选与
//! 多选枚举），URL 模式提供「打开链接」与完成确认。
//!
//! 输入框实体在构造与状态库回调里按需创建（带 window），render 期只做兜底。

use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::component::IconName;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use serde_json::{Map, Value};
use zhuye_protocol::{McpElicitationField, McpElicitationFieldKind, McpElicitationKind};

use crate::stores::state_accessors::PendingTakeover;
use crate::stores::types::PendingElicitation;
use crate::theme::tokens::{RADIUS_SM, ZhuyeTheme};
use crate::ui::conversation::takeovers::{TakeoversView, respond_elicit, takeover_shell};
use crate::ui::primitives::{danger_btn, named_debug_selector, pill_btn, tr};

/// 单个表单字段的用户原始输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FieldValue {
    Text(String),
    Bool(bool),
    Selected(BTreeSet<String>),
}

/// 表单未通过校验的原因（面板据此给出对应提示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormError {
    /// 必填项未填。
    MissingRequired,
    /// 数值字段填入了无法解析的内容。
    InvalidNumber,
}

impl FormError {
    /// 对应的提示文案键。
    fn hint_key(self) -> &'static str {
        match self {
            FormError::MissingRequired => "elicit.incomplete",
            FormError::InvalidNumber => "elicit.invalidNumber",
        }
    }
}

/// 按服务端 schema 把用户输入组装成回执 `content`（`{字段名: 值}`）。
///
/// - 文本去首尾空白后非空才回传；数值按 `integer` 标记解析为整数或浮点；
/// - 布尔开关的值恒回传；
/// - 枚举按服务端声明顺序回传，多选为数组、单选为字符串；
/// - 非必填且未填的字段省略。
///
/// `Err` = 必填项缺失或数值无法解析：不放行，留在面板。
pub(crate) fn build_form_content<'a>(
    fields: &[McpElicitationField],
    values: &BTreeMap<&'a str, FieldValue>,
) -> Result<Map<String, Value>, FormError> {
    let mut content = Map::new();
    for field in fields {
        let filled = match values.get(field.name.as_str()) {
            Some(value) => filled_value(field, value)?,
            None => None,
        };
        match filled {
            Some(value) => {
                content.insert(field.name.clone(), value);
            }
            None if field.required => return Err(FormError::MissingRequired),
            None => {}
        }
    }
    Ok(content)
}

/// 单个字段的回执值；未填返回 `None`，数值无法解析返回 `Err`。
fn filled_value(
    field: &McpElicitationField,
    value: &FieldValue,
) -> Result<Option<Value>, FormError> {
    Ok(match (&field.kind, value) {
        (McpElicitationFieldKind::Text { .. }, FieldValue::Text(text)) => {
            let text = text.trim();
            (!text.is_empty()).then(|| Value::String(text.to_string()))
        }
        (McpElicitationFieldKind::Number { integer }, FieldValue::Text(text)) => {
            let raw = text.trim();
            if raw.is_empty() {
                None
            } else if *integer {
                let parsed = raw.parse::<i64>().map_err(|_| FormError::InvalidNumber)?;
                Some(Value::Number(parsed.into()))
            } else {
                let parsed = raw.parse::<f64>().map_err(|_| FormError::InvalidNumber)?;
                let number =
                    serde_json::Number::from_f64(parsed).ok_or(FormError::InvalidNumber)?;
                Some(Value::Number(number))
            }
        }
        (McpElicitationFieldKind::Boolean, FieldValue::Bool(on)) => Some(Value::Bool(*on)),
        (McpElicitationFieldKind::Enum { options, multi }, FieldValue::Selected(selected)) => {
            // 按服务端声明顺序回传，只认仍在候选项内的选择。
            let chosen: Vec<Value> = options
                .iter()
                .filter(|option| selected.contains(*option))
                .map(|option| Value::String(option.clone()))
                .collect();
            if chosen.is_empty() {
                None
            } else if *multi {
                Some(Value::Array(chosen))
            } else {
                Some(chosen[0].clone())
            }
        }
        // 输入形态与字段类型不符：按未填处理。
        _ => None,
    })
}

impl TakeoversView {
    /// 按首个待答的 Elicitation 同步输入状态；换到新请求时清空旧值，并为
    /// 文本 / 数值字段重建输入框实体（需要 window，故只在构造与状态库回调
    /// 里调用，render 期仅兜底）。
    pub(crate) fn sync_elicitation(
        &mut self,
        pending: Option<&PendingTakeover>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(PendingTakeover::Elicitation(elicit)) = pending else {
            return;
        };
        if self.active_elicit_id == elicit.id {
            return;
        }
        self.active_elicit_id = elicit.id.clone();
        self.elicit_inputs.clear();
        self.elicit_bools.clear();
        self.elicit_selected.clear();
        self.elicit_error = None;
        let McpElicitationKind::Form { fields } = &elicit.kind else {
            return;
        };
        for field in fields {
            match &field.kind {
                McpElicitationFieldKind::Text { secret } => {
                    // 敏感字段掩码显示（协议要求掩码且不得回显）。
                    self.elicit_inputs
                        .push(cx.new(|cx| InputState::new(window, cx).masked(*secret)));
                }
                McpElicitationFieldKind::Number { .. } => {
                    self.elicit_inputs
                        .push(cx.new(|cx| InputState::new(window, cx)));
                }
                McpElicitationFieldKind::Boolean => {
                    self.elicit_bools.insert(field.name.clone(), false);
                }
                McpElicitationFieldKind::Enum { .. } => {
                    self.elicit_selected
                        .insert(field.name.clone(), BTreeSet::new());
                }
            }
        }
    }

    /// Elicitation 接管面板：表单按字段逐项收集，URL 模式引导外部完成。
    pub(crate) fn render_elicitation(
        &mut self,
        elicit: &PendingElicitation,
        window: &mut Window,
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        // 视图晚于请求创建且回调未覆盖到的时序：在此补一次同步。
        if self.active_elicit_id != elicit.id {
            let pending = PendingTakeover::Elicitation(elicit.clone());
            self.sync_elicitation(Some(&pending), window, cx);
        }
        let shell = takeover_shell(
            IconName::Network,
            format!("MCP · {}", elicit.server),
            t.accent,
            t,
        )
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_2)
                .child(elicit.message.clone()),
        );
        match &elicit.kind {
            McpElicitationKind::Form { fields } => {
                self.render_elicitation_form(shell, &elicit.id, fields, t, cx)
            }
            McpElicitationKind::Link { url } => {
                render_elicitation_link(shell, &elicit.id, url, t, cx)
            }
        }
    }

    fn render_elicitation_form(
        &mut self,
        shell: gpui_kit::Div,
        id: &str,
        fields: &[McpElicitationField],
        t: &ZhuyeTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let mut form = shell;
        let mut next_input = 0usize;
        for (field_idx, field) in fields.iter().enumerate() {
            let control: gpui_kit::AnyElement = match &field.kind {
                McpElicitationFieldKind::Text { .. } | McpElicitationFieldKind::Number { .. } => {
                    let input = self.elicit_inputs.get(next_input).cloned();
                    next_input += 1;
                    match input {
                        Some(input) => Input::new(&input).into_any_element(),
                        None => div().into_any_element(),
                    }
                }
                McpElicitationFieldKind::Boolean => {
                    let name = field.name.clone();
                    let on = self.elicit_bools.get(&name).copied().unwrap_or(false);
                    let label = tr(if on { "common.on" } else { "common.off" }, cx);
                    pill_btn(format!("elicit-{field_idx}"), label, on, t)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let on = !this.elicit_bools.get(&name).copied().unwrap_or(false);
                            this.elicit_bools.insert(name.clone(), on);
                            this.elicit_error = None;
                            cx.notify();
                        }))
                        .into_any_element()
                }
                McpElicitationFieldKind::Enum { options, multi } => {
                    let mut row = div().flex().flex_wrap().gap(px(6.0));
                    for (option_idx, option) in options.iter().enumerate() {
                        let (name, option) = (field.name.clone(), option.clone());
                        let multi = *multi;
                        let selected = self
                            .elicit_selected
                            .get(&name)
                            .is_some_and(|chosen| chosen.contains(&option));
                        row = row.child(
                            pill_btn(
                                format!("elicit-{field_idx}-{option_idx}"),
                                option.clone(),
                                selected,
                                t,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let chosen =
                                        this.elicit_selected.entry(name.clone()).or_default();
                                    if !multi {
                                        chosen.clear();
                                    }
                                    if !chosen.insert(option.clone()) {
                                        chosen.remove(&option);
                                    }
                                    this.elicit_error = None;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    row.into_any_element()
                }
            };
            form = form.child(field_label(field, t)).child(control);
        }

        let (id_ok, id_no) = (id.to_string(), id.to_string());
        let fields = fields.to_vec();
        form.when_some(self.elicit_error, |el, error| {
            el.child(
                named_debug_selector(div().id("elicit-error"), &"elicit-error".into())
                    .text_size(px(t.fs_xs))
                    .text_color(t.warn)
                    .child(tr(error.hint_key(), cx)),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    pill_btn("elicit-accept", tr("common.confirm", cx), true, t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            match build_form_content(&fields, &this.elicitation_values(&fields, cx))
                            {
                                Ok(content) => respond_elicit(
                                    id_ok.clone(),
                                    "accept",
                                    Some(Value::Object(content)),
                                    cx,
                                ),
                                Err(error) => {
                                    this.elicit_error = Some(error);
                                    cx.notify();
                                }
                            }
                        }),
                    ),
                )
                .child(
                    danger_btn("elicit-decline", tr("approval.deny", cx), t).on_click(
                        move |_, _, cx| respond_elicit(id_no.clone(), "decline", None, cx),
                    ),
                ),
        )
        .into_any_element()
    }

    /// 汇总各字段当前的用户输入（按字段名索引）。
    pub(crate) fn elicitation_values<'a>(
        &self,
        fields: &'a [McpElicitationField],
        cx: &App,
    ) -> BTreeMap<&'a str, FieldValue> {
        let mut values = BTreeMap::new();
        let mut next_input = 0usize;
        for field in fields {
            let value = match &field.kind {
                McpElicitationFieldKind::Text { .. } | McpElicitationFieldKind::Number { .. } => {
                    let text = self
                        .elicit_inputs
                        .get(next_input)
                        .map(|input| input.read(cx).value().to_string())
                        .unwrap_or_default();
                    next_input += 1;
                    FieldValue::Text(text)
                }
                McpElicitationFieldKind::Boolean => {
                    FieldValue::Bool(self.elicit_bools.get(&field.name).copied().unwrap_or(false))
                }
                McpElicitationFieldKind::Enum { .. } => FieldValue::Selected(
                    self.elicit_selected
                        .get(&field.name)
                        .cloned()
                        .unwrap_or_default(),
                ),
            };
            values.insert(field.name.as_str(), value);
        }
        values
    }
}

/// 字段标题（服务端 `title`，缺省用字段名）+ 必填星标与说明。
fn field_label(field: &McpElicitationField, t: &ZhuyeTheme) -> gpui_kit::Div {
    let title = field.title.clone().unwrap_or_else(|| field.name.clone());
    let title = if field.required {
        format!("{title} *")
    } else {
        title
    };
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(div().text_size(px(t.fs_sm)).text_color(t.fg).child(title))
        .when_some(field.description.clone(), |el, description| {
            el.child(
                div()
                    .text_size(px(t.fs_xs))
                    .text_color(t.fg_3)
                    .child(description),
            )
        })
}

/// URL 引导模式：打开服务端给的外部链接完成操作，回到面板确认或拒绝。
fn render_elicitation_link(
    shell: gpui_kit::Div,
    id: &str,
    url: &str,
    t: &ZhuyeTheme,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    let (open, done, cancel) = (url.to_string(), id.to_string(), id.to_string());
    shell
        .child(
            div()
                .text_size(px(t.fs_sm))
                .text_color(t.fg_3)
                .child(tr("elicit.linkHint", cx)),
        )
        .child(
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_SM))
                .bg(t.bg)
                .border_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(url.to_string()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    pill_btn("elicit-open", tr("common.open", cx), false, t).on_click(
                        move |_, _, cx| {
                            crate::os::open_safe_external_url(&open, cx);
                        },
                    ),
                )
                .child(
                    pill_btn("elicit-accept", tr("common.done", cx), true, t)
                        .on_click(move |_, _, cx| respond_elicit(done.clone(), "accept", None, cx)),
                )
                .child(
                    danger_btn("elicit-decline", tr("approval.deny", cx), t).on_click(
                        move |_, _, cx| respond_elicit(cancel.clone(), "decline", None, cx),
                    ),
                ),
        )
        .into_any_element()
}
