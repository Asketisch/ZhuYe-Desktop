//! submit 边界的插件与用户 `/command` 命令展开。

use zhuye_plugin::SharedPluginRuntime;
use zhuye_protocol::{Op, Submission, UserInputItem};

/// submit 边界的插件命令展开：命中 `/plugin:ns:name args` 或用户命令目录时替换首个 Text 正文。
pub async fn expand_submission(
    plugin_runtime: &SharedPluginRuntime,
    submission: Submission,
) -> anyhow::Result<Submission> {
    let registry = {
        let guard = plugin_runtime.lock().await;
        match guard.as_ref() {
            Some(rt) => rt.commands(),
            None => return Ok(submission),
        }
    };
    expand_with_registry(&registry, submission)
}

/// 展开内核（生产路径与单测共用）：对 `Op::UserInput` 首个 Text 条目做命令匹配与替换。
pub(crate) fn expand_with_registry(
    registry: &zhuye_plugin::CommandRegistry,
    mut submission: Submission,
) -> anyhow::Result<Submission> {
    let text = match &submission.op {
        Op::UserInput { items, .. } => items.iter().find_map(|item| match item {
            UserInputItem::Text { text } => Some(text.clone()),
            _ => None,
        }),
        _ => return Ok(submission),
    };
    let Some(text) = text.filter(|t| t.trim_start().starts_with('/')) else {
        return Ok(submission);
    };

    match zhuye_plugin::expand_user_input(&text, registry) {
        None => Ok(submission),
        Some(Ok(expanded)) => {
            tracing::info!(command = %expanded.name, "plugin command expanded");
            replace_first_text(&mut submission, expanded.body.trim_end());
            submission.source_command = Some(expanded.name);
            Ok(submission)
        }
        Some(Err(e)) => {
            let name = text
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_start_matches('/');
            Err(anyhow::anyhow!("插件命令 `{name}` 展开失败: {e}"))
        }
    }
}

fn replace_first_text(submission: &mut Submission, body: &str) {
    if let Op::UserInput { items, .. } = &mut submission.op {
        for item in items.iter_mut() {
            if let UserInputItem::Text { text } = item {
                *text = body.to_string();
                break;
            }
        }
    }
}
