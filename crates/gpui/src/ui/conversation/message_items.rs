//! 聊天消息流单条非实体子组件（子代理提示 / 系统注释 / 错误卡 / 压缩统计 / 计划草稿）。

use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled, div, px};

use crate::theme::tokens::{RADIUS_MD, RADIUS_XS, ZhuyeTheme};
use crate::ui::conversation::activity::GroupedTurnBlock;
use crate::ui::primitives::{badge_pill, tr_vars};

/// 格式化单轮错误标题文本（携带非空错误码前缀）。
pub(crate) fn format_turn_error_message(code: &str, message: &str) -> String {
    if code.is_empty() {
        message.to_string()
    } else {
        format!("[{code}] {message}")
    }
}

/// 渲染纯展示型消息流块（子代理注记、系统提示、错误卡、压缩徽标、计划草稿卡）。
///
/// 需要缓存 GPUI 实体或绑定状态回调的块（Markdown / Thinking / ActivityGroup / QuestionCard）
/// 由调用方 `MessageListView` 处理，此处统一返回 `None`。
pub(crate) fn render_passive_turn_block(
    block: &GroupedTurnBlock,
    t: &ZhuyeTheme,
    cx: &App,
) -> Option<AnyElement> {
    match block {
        GroupedTurnBlock::SubagentNote { role, text, .. } => Some(
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.line)
                .text_size(px(t.fs_xs))
                .child(badge_pill(role.clone(), t.accent_bg, t.accent, t))
                .child(div().mt(px(4.0)).text_color(t.fg_2).child(text.clone()))
                .into_any_element(),
        ),
        GroupedTurnBlock::SystemNote { text } => Some(
            div()
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(RADIUS_XS))
                .bg(t.fill)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_3)
                .child(text.clone())
                .into_any_element(),
        ),
        GroupedTurnBlock::Error { code, message } => Some(
            div()
                .p(px(10.0))
                .rounded(px(RADIUS_MD))
                .bg(t.danger_bg)
                .border_1()
                .border_color(t.danger.opacity(0.45))
                .text_size(px(t.fs_sm))
                .text_color(t.danger)
                .child(format_turn_error_message(code, message))
                .into_any_element(),
        ),
        GroupedTurnBlock::Compaction {
            removed_messages,
            before_tokens,
            after_tokens,
        } => Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .py(px(4.0))
                .child(badge_pill(
                    tr_vars(
                        "chat.compactedSummary",
                        &[
                            ("removed", removed_messages.to_string()),
                            ("before", before_tokens.to_string()),
                            ("after", after_tokens.to_string()),
                        ],
                        cx,
                    ),
                    t.fill,
                    t.fg_3,
                    t,
                ))
                .into_any_element(),
        ),
        GroupedTurnBlock::PlanDraft { markdown, .. } => Some(
            div()
                .p(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(t.surface)
                .border_1()
                .border_color(t.accent_line)
                .text_size(px(t.fs_xs))
                .text_color(t.fg_2)
                .child(tr_vars(
                    "chat.planDraftChars",
                    &[("count", markdown.chars().count().to_string())],
                    cx,
                ))
                .into_any_element(),
        ),
        GroupedTurnBlock::UserAttachments { .. }
        | GroupedTurnBlock::UserText { .. }
        | GroupedTurnBlock::Thinking { .. }
        | GroupedTurnBlock::ActivityGroup { .. }
        | GroupedTurnBlock::AssistantMarkdown { .. }
        | GroupedTurnBlock::QuestionCard { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;
    use crate::theme::ThemeState;

    #[test]
    fn error_message_prefixes_non_empty_code() {
        assert_eq!(format_turn_error_message("", "boom"), "boom");
        assert_eq!(
            format_turn_error_message("E_RATE", "limit"),
            "[E_RATE] limit"
        );
    }

    #[gpui_kit::test]
    fn passive_block_renderer_covers_all_status_variants(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let t = ThemeState::current(cx);
            let blocks = [
                GroupedTurnBlock::SubagentNote {
                    child_id: "sub-1".into(),
                    role: "reviewer".into(),
                    text: "done".into(),
                },
                GroupedTurnBlock::SystemNote {
                    text: "resumed".into(),
                },
                GroupedTurnBlock::Error {
                    code: "E1".into(),
                    message: "failed".into(),
                },
                GroupedTurnBlock::Compaction {
                    removed_messages: 4,
                    before_tokens: 1000,
                    after_tokens: 200,
                },
                GroupedTurnBlock::PlanDraft {
                    draft_id: "draft-1".into(),
                    markdown: "# plan".into(),
                },
            ];
            for b in &blocks {
                assert!(render_passive_turn_block(b, &t, cx).is_some());
            }
            assert!(
                render_passive_turn_block(
                    &GroupedTurnBlock::UserText { text: "hi".into() },
                    &t,
                    cx
                )
                .is_none()
            );
        });
    }
}
