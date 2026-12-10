//! 设置页行为分区内置 AST 代码分析语言网格只读状态卡片（复用 `zhuye_ast::LanguageGrid`）。

use gpui_kit::{App, IntoElement, ParentElement as _, Styled, div, px};
use zhuye_desktop_host::services;

use crate::theme::tokens::ZhuyeTheme;
use crate::ui::primitives::{badge_pill, tr, tr_vars};
use crate::ui::settings::sections::settings_card;

/// 渲染 `zhuye-ast` 编译启用的全部语法语言标签列表。
pub(crate) fn render_ast_languages_card(t: &ZhuyeTheme, cx: &App) -> impl IntoElement {
    let langs = services::runtime_status::list_ast_languages();
    settings_card(
        tr_vars(
            "settings.behavior.astCard",
            &[("count", langs.len().to_string())],
            cx,
        ),
        t,
    )
    .child(
        div()
            .text_size(px(t.fs_xs))
            .text_color(t.fg_4)
            .child(tr("settings.behavior.astDesc", cx)),
    )
    .child(
        div().flex().flex_wrap().gap(px(4.0)).children(
            langs
                .into_iter()
                .map(|lang| badge_pill(lang, t.surface_2, t.fg_2, t)),
        ),
    )
}
