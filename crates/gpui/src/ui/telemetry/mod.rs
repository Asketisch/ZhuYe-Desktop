//! Wave 3 遥测与可观测性视图族：
//! - `TracePageView`（`/trace`：LLM Model-IO 调用流 + Span 父子树 + Activity/Inbox 审计 + Media Studio）
//! - `UsagePageView`（`/usage` 与设置 `usage` 档：单会话统计 + 91 天活动热力图 + 全量模型用量 + Live 表 + Rate Cards）

pub mod activity_tab;
pub mod media_tab;
mod trace_list;
pub mod trace_page;
#[cfg(all(test, feature = "test-support"))]
mod trace_page_tests;
mod trace_waterfall;
mod usage_charts;
pub mod usage_page;

pub use trace_page::TracePageView;
pub use usage_page::UsagePageView;
