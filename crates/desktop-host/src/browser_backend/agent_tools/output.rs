//! 原生浏览器工具的统一文本输出构造（成功 / 失败两态 `ToolOutput`）。

use serde_json::Value;
use zhuye_protocol::ContentBlock;
use zhuye_tools::ToolOutput;

pub(in crate::browser_backend) fn ok_text(text: impl Into<String>, meta: Value) -> ToolOutput {
    ToolOutput {
        content: vec![ContentBlock::text(text)],
        is_error: false,
        metadata: meta,
        elapsed_ms: 0,
    }
}

pub(in crate::browser_backend) fn err_text(text: impl Into<String>, meta: Value) -> ToolOutput {
    ToolOutput {
        content: vec![ContentBlock::text(text)],
        is_error: true,
        metadata: meta,
        elapsed_ms: 0,
    }
}
