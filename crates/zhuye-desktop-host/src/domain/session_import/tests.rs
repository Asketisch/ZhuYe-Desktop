//! `domain::session_import` 单元测试与端到端 Round-Trip 验证。

use std::path::Path;

use zhuye_protocol::{ContentBlock, MessageRole, RolloutRecord};
use zhuye_rollout::index::{list_sessions, read_session_name, session_stats};
use zhuye_rollout::replay;

use super::*;

#[tokio::test]
async fn claude_code_parses_folds_turns_usage_images_and_roundtrips_rollout() {
    let tid = "11111111-2222-4333-8444-555555555555";
    let jsonl = format!(
        r#"{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-10T08:30:00Z","cwd":"/repo/app","isMeta":true,"message":{{"role":"user","content":"Caveat: noise"}}}}
{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-10T08:30:01Z","cwd":"/repo/app","message":{{"role":"user","content":[{{"type":"text","text":"请读取 README"}},{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"iVBORw=="}}}}]}}}}
{{"type":"assistant","sessionId":"{tid}","timestamp":"2026-10-10T08:30:02Z","message":{{"role":"assistant","model":"anthropic/claude-sonnet-4-5","content":[{{"type":"thinking","thinking":"先查文件"}},{{"type":"text","text":"我去读一下"}},{{"type":"tool_use","id":"call_1","name":"read_file","input":{{"path":"README.md"}}}}],"usage":{{"input_tokens":100,"cache_read_input_tokens":800,"cache_creation_input_tokens":50,"output_tokens":30}}}}}}
{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-10T08:30:03Z","cwd":"/repo/app","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"call_1","content":"hello readme","is_error":false}}]}}}}
{{"type":"assistant","sessionId":"{tid}","timestamp":"2026-10-10T08:30:04Z","message":{{"role":"assistant","model":"anthropic/claude-sonnet-4-5","content":[{{"type":"text","text":"读取完成"}}],"usage":{{"input_tokens":20,"cache_read_input_tokens":850,"output_tokens":10}}}}}}
{{"type":"ai-title","sessionId":"{tid}","aiTitle":"读取 README 概览"}}
{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-10T08:31:00Z","cwd":"/repo/app","isCompactSummary":true,"message":{{"role":"user","content":"摘要内容"}}}}"#
    );

    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join(format!("{tid}.jsonl"));
    std::fs::write(&src, jsonl).unwrap();

    assert_eq!(sniff_format(&src), Some(ImportSourceKind::ClaudeCode));

    let base = tmp.path().join("sessions");
    let opts = ImportOptions {
        include_thinking: true,
        ..Default::default()
    };
    let report = import_paths(
        &base,
        std::slice::from_ref(&src),
        ImportSourceKind::Auto,
        &opts,
    );
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.imported.len(), 1);
    assert_eq!(report.imported[0].thread_id, tid);
    assert_eq!(report.imported[0].title, "读取 README 概览");

    let sessions = list_sessions(&base).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].workspace.as_deref(), Some("/repo/app"));
    assert_eq!(sessions[0].model, "anthropic/claude-sonnet-4-5");
    assert_eq!(
        read_session_name(&base, sessions[0].session_id)
            .unwrap()
            .as_deref(),
        Some("读取 README 概览")
    );

    let replayed = replay(&base, sessions[0].session_id).await.unwrap();
    assert!(matches!(replayed[0], RolloutRecord::SessionMeta { .. }));
    assert!(
        replayed
            .iter()
            .any(|r| matches!(r, RolloutRecord::Compaction { .. }))
    );

    let assistant_msg = replayed
        .iter()
        .find_map(|r| match r {
            RolloutRecord::Message {
                role: MessageRole::Assistant,
                content,
                ..
            } => Some(content),
            _ => None,
        })
        .unwrap();
    let blocks: Vec<ContentBlock> = serde_json::from_value(assistant_msg.clone()).unwrap();
    assert!(matches!(&blocks[0], ContentBlock::Text { text } if text.contains("<thinking>")));
    assert!(matches!(&blocks[2], ContentBlock::ToolUse { id, .. } if id == "call_1"));
    assert!(matches!(&blocks[3], ContentBlock::ToolResult { call_id, .. } if call_id == "call_1"));

    let stats = session_stats(&base, sessions[0].session_id).unwrap();
    assert_eq!(stats.cached_tokens, 1650);
    assert_eq!(stats.input_tokens, 1820);
    assert_eq!(stats.output_tokens, 40);
}

#[test]
fn codex_parses_tools_encrypted_reasoning_warning_and_idempotency() {
    let tid = "22222222-3333-4444-8555-666666666666";
    let jsonl = format!(
        r#"{{"timestamp":"2026-10-12T09:00:00Z","type":"session_meta","payload":{{"id":"{tid}","cwd":"/repo/codex"}}}}
{{"timestamp":"2026-10-12T09:00:01Z","type":"turn_context","payload":{{"model":"openai/gpt-6.1-terra","cwd":"/repo/codex"}}}}
{{"timestamp":"2026-10-12T09:00:02Z","type":"response_item","payload":{{"type":"message","role":"developer","content":[{{"type":"input_text","text":"internal prompt"}}]}}}}
{{"timestamp":"2026-10-12T09:00:03Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"<environment_context>ignore</environment_context>"}},{{"type":"input_text","text":"修复构建错误"}}]}}}}
{{"timestamp":"2026-10-12T09:00:04Z","type":"response_item","payload":{{"type":"reasoning","encrypted_content":"opaque"}}}}
{{"timestamp":"2026-10-12T09:00:05Z","type":"response_item","payload":{{"type":"function_call","call_id":"fn_1","name":"bash","arguments":"{{\"cmd\":\"cargo test\"}}"}}}}
{{"timestamp":"2026-10-12T09:00:06Z","type":"response_item","payload":{{"type":"function_call_output","call_id":"fn_1","output":"ok"}}}}
{{"timestamp":"2026-10-12T09:00:07Z","type":"response_item","payload":{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"已全部通过"}}]}}}}
{{"timestamp":"2026-10-12T09:00:08Z","type":"token_usage_record","payload":{{"turn_token_usage":{{"input_tokens":500,"cached_input_tokens":400,"output_tokens":50}}}}}}"#
    );

    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("rollout-test.jsonl");
    std::fs::write(&src, jsonl).unwrap();
    assert_eq!(sniff_format(&src), Some(ImportSourceKind::Codex));

    let base = tmp.path().join("sessions");

    // 1) dry_run 只预演不写盘
    let dry_report = import_paths(
        &base,
        std::slice::from_ref(&src),
        ImportSourceKind::Codex,
        &ImportOptions {
            dry_run: true,
            ..Default::default()
        },
    );
    assert_eq!(dry_report.imported.len(), 1);
    assert!(dry_report.imported[0].path.is_none());
    assert!(
        dry_report.imported[0]
            .warnings
            .iter()
            .any(|w| w.contains("encrypted-reasoning"))
    );
    assert!(list_sessions(&base).unwrap().is_empty());

    // 2) 实际写入
    let write_report = import_paths(
        &base,
        std::slice::from_ref(&src),
        ImportSourceKind::Auto,
        &ImportOptions::default(),
    );
    assert_eq!(write_report.imported.len(), 1);
    assert_eq!(write_report.imported[0].title, "修复构建错误");
    assert!(Path::new(write_report.imported[0].path.as_deref().unwrap()).exists());

    // 3) 重复导入默认跳过；开启 force 可覆写更新
    let dup_report = import_paths(
        &base,
        std::slice::from_ref(&src),
        ImportSourceKind::Auto,
        &ImportOptions::default(),
    );
    assert_eq!(dup_report.skipped.len(), 1);
    assert!(dup_report.imported.is_empty());

    let force_report = import_paths(
        &base,
        std::slice::from_ref(&src),
        ImportSourceKind::Auto,
        &ImportOptions {
            force: true,
            ..Default::default()
        },
    );
    assert_eq!(force_report.imported.len(), 1);
    assert!(force_report.skipped.is_empty());
}

#[test]
fn convert_drops_orphan_tool_results_and_zhuye_jsonl_reimports() {
    let tid = zhuye_protocol::ThreadId::new();
    let mut sess = ImportedSession {
        kind: ImportSourceKind::Codex,
        source_id: tid.to_string(),
        thread_id: tid,
        model: "openai/test".into(),
        started_at: chrono::Utc::now(),
        workspace: None,
        title: Some("导出再导入".into()),
        entries: vec![Entry::Turn(ImportedTurn {
            turn_id: zhuye_protocol::TurnId::new(),
            started_at: None,
            user: vec![UserBlock::Text {
                text: "测试".into(),
            }],
            assistant: vec![
                IrBlock::ToolResult {
                    call_id: "orphan".into(),
                    output: "drop me".into(),
                    is_error: false,
                },
                IrBlock::Text {
                    text: "保留回复".into(),
                },
            ],
            usage: None,
        })],
        warnings: Vec::new(),
    };
    let recs = imported_to_records(&sess, &ImportOptions::default());
    let assistant = recs
        .iter()
        .find_map(|r| match r {
            RolloutRecord::Message {
                role: MessageRole::Assistant,
                content,
                ..
            } => Some(content),
            _ => None,
        })
        .unwrap();
    let blocks: Vec<ContentBlock> = serde_json::from_value(assistant.clone()).unwrap();
    assert_eq!(blocks.len(), 1);
    assert!(matches!(&blocks[0], ContentBlock::Text { text } if text == "保留回复"));

    let tmp = tempfile::tempdir().unwrap();
    let src_base = tmp.path().join("src_base");
    sess.thread_id = zhuye_protocol::ThreadId::new();
    let recs2 = imported_to_records(&sess, &ImportOptions::default());
    let written = write_session(&src_base, &sess, &recs2, false).unwrap();

    let dst_base = tmp.path().join("dst_base");
    let discovered = inspect_paths(
        &dst_base,
        std::slice::from_ref(&written.path),
        ImportSourceKind::Auto,
    );
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].kind, ImportSourceKind::ZhuyeJsonl);
    assert!(!discovered[0].already_exists);

    let reimport = import_paths(
        &dst_base,
        &[written.path],
        ImportSourceKind::Auto,
        &ImportOptions::default(),
    );
    assert_eq!(reimport.imported.len(), 1);
    assert_eq!(list_sessions(&dst_base).unwrap().len(), 1);
}

#[test]
fn discover_sessions_with_home_scans_multiple_sources_and_skips_empty_batch_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let base = tmp.path().join("sessions");

    let claude_dir = home.join(".claude").join("projects").join("ws-a");
    let codex_dir = home
        .join(".codex")
        .join("sessions")
        .join("2026")
        .join("10")
        .join("15");
    std::fs::create_dir_all(&claude_dir).unwrap();
    std::fs::create_dir_all(&codex_dir).unwrap();

    let cid = "33333333-4444-4555-8666-777777777777";
    let xid = "44444444-5555-4666-8777-888888888888";

    std::fs::write(
        claude_dir.join(format!("{cid}.jsonl")),
        format!(
            r#"{{"type":"user","sessionId":"{cid}","timestamp":"2026-10-01T08:00:00Z","cwd":"/ws/a","message":{{"role":"user","content":"旧会话问题"}}}}
{{"type":"assistant","sessionId":"{cid}","timestamp":"2026-10-01T08:00:02Z","message":{{"role":"assistant","model":"anthropic/claude-sonnet-4-5","content":[{{"type":"text","text":"回答A"}}]}}}}"#
        ),
    )
    .unwrap();

    let codex_file = codex_dir.join(format!("rollout-{xid}.jsonl"));
    std::fs::write(
        &codex_file,
        format!(
            r#"{{"timestamp":"2026-10-15T12:00:00Z","type":"session_meta","payload":{{"id":"{xid}","cwd":"/ws/b"}}}}
{{"timestamp":"2026-10-15T12:00:01Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"新会话问题"}}]}}}}"#
        ),
    )
    .unwrap();

    let all = discover_sessions_with_home(&base, Some(&home), ImportSourceKind::Auto);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].thread_id, xid);
    assert_eq!(all[0].kind, ImportSourceKind::Codex);
    assert_eq!(all[1].thread_id, cid);
    assert_eq!(all[1].kind, ImportSourceKind::ClaudeCode);
    assert!(!all[0].already_exists && !all[1].already_exists);

    assert_eq!(
        discover_sessions_with_home(&base, Some(&home), ImportSourceKind::ClaudeCode).len(),
        1
    );
    assert_eq!(
        discover_sessions_with_home(&base, Some(&home), ImportSourceKind::Codex).len(),
        1
    );

    // 仅含空会话 / 无法识别文件时，有效项正常入盘而无效项进入 skipped/failed，不中断整批
    let empty_claude = claude_dir.join("55555555-6666-4777-8888-999999999999.jsonl");
    std::fs::write(
        &empty_claude,
        r#"{"type":"user","sessionId":"55555555-6666-4777-8888-999999999999","isMeta":true,"message":{"role":"user","content":"Caveat: only meta"}}"#,
    )
    .unwrap();
    let batch = import_paths(
        &base,
        &[codex_file, empty_claude],
        ImportSourceKind::Auto,
        &ImportOptions::default(),
    );
    assert_eq!(batch.imported.len(), 1);
    assert_eq!(batch.skipped.len(), 1);
    assert!(batch.failed.is_empty());

    let after = discover_sessions_with_home(&base, Some(&home), ImportSourceKind::Auto);
    assert!(
        after
            .iter()
            .find(|s| s.thread_id == xid)
            .unwrap()
            .already_exists
    );
    assert!(
        !after
            .iter()
            .find(|s| s.thread_id == cid)
            .unwrap()
            .already_exists
    );
}

#[test]
fn claude_probe_handles_leading_snapshot_line_without_session_id() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("snapshot-first.jsonl");
    let tid = "77777777-8888-4999-8aaa-cccccccccccc";
    std::fs::write(
        &file,
        format!(
            r#"{{"type":"file-history-snapshot","messageId":"m1","snapshot":{{}}}}
{{"type":"user","sessionId":"{tid}","timestamp":"2026-10-18T10:00:00Z","cwd":"/demo/snap","message":{{"role":"user","content":"首行快照后正常识别"}}}}"#
        ),
    )
    .unwrap();
    assert_eq!(sniff_format(&file), Some(ImportSourceKind::ClaudeCode));
}

#[test]
fn codex_assistant_only_subagent_session_derives_preview_title_and_lists() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let base = tmp.path().join("sessions");
    let codex_dir = home.join(".codex/sessions/2026/12/04");
    std::fs::create_dir_all(&codex_dir).unwrap();

    let tid = "01a23cc2-33d5-7db3-a8d2-8c10299e8c1f";
    let src = codex_dir.join(format!("rollout-2026-12-04T00-34-49-{tid}.jsonl"));
    std::fs::write(
        &src,
        format!(
            r#"{{"timestamp":"2026-12-03T16:34:50Z","type":"session_meta","payload":{{"id":"{tid}","cwd":"/repo/pages","source":{{"subagent":{{"thread_spawn":{{"parent_thread_id":"01a23ca9-6fbb-79e0-b8e6-23b045a8591e","depth":1}}}}}}}}}}
{{"timestamp":"2026-12-03T16:34:50Z","type":"turn_context","payload":{{"model":"gpt-6.2-sol","cwd":"/repo/pages"}}}}
{{"timestamp":"2026-12-03T16:34:50Z","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"<environment_context><cwd>/repo/pages</cwd></environment_context>"}}]}}}}
{{"timestamp":"2026-12-03T16:34:55Z","type":"response_item","payload":{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"我会先核对仓库约定与榜单结构，再完成赞助页。"}}]}}}}
{{"timestamp":"2026-12-03T16:34:56Z","type":"token_usage_record","payload":{{"turn_token_usage":{{"input_tokens":100,"output_tokens":20}}}}}}"#
        ),
    )
    .unwrap();

    let discovered = discover_sessions_with_home(&base, Some(&home), ImportSourceKind::Auto);
    assert_eq!(discovered.len(), 1);
    assert_eq!(
        discovered[0].title,
        "我会先核对仓库约定与榜单结构，再完成赞助页。"
    );

    let report = import_paths(
        &base,
        &[src],
        ImportSourceKind::Auto,
        &ImportOptions::default(),
    );
    assert_eq!(report.imported.len(), 1);
    assert_eq!(
        report.imported[0].title,
        "我会先核对仓库约定与榜单结构，再完成赞助页。"
    );
    let listed = list_sessions(&base).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].session_id.to_string(), tid);
}
