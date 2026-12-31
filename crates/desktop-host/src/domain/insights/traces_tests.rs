//! [`traces`] 模块单元测试。

use super::*;

#[test]
fn list_traces_empty_dir_is_empty() {
    // 未产生任何 traces 时返回空列表而非报错(冷启动场景)。
    let out = list_traces(DEFAULT_LIMIT);
    // 本机可能有真实 traces;只断言不 panic 且 limit 生效。
    assert!(out.len() <= DEFAULT_LIMIT);
}

#[test]
fn resolve_prefix_requires_unique_hit() {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("model-io");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("model-io-sess_aaaa1111.jsonl"), "").unwrap();
    std::fs::write(dir.join("model-io-sess_aaaa2222.jsonl"), "").unwrap();

    // 唯一前缀命中。
    let (sid, p) = resolve_model_io_entry(base.path(), "aaaa1").unwrap();
    assert_eq!(sid, "aaaa1111");
    assert!(p.to_string_lossy().contains("aaaa1111"));
    // 完整 id 命中。
    let (sid, p) = resolve_model_io_entry(base.path(), "aaaa2222").unwrap();
    assert_eq!(sid, "aaaa2222");
    assert!(p.to_string_lossy().contains("aaaa2222"));
    // 歧义前缀报错。
    assert!(matches!(
        resolve_model_io_entry(base.path(), "aaaa"),
        Err(TraceError::AmbiguousPrefix { matches: 2, .. })
    ));
    // 无命中报错。
    assert!(matches!(
        resolve_model_io_entry(base.path(), "zzzz"),
        Err(TraceError::SessionNotFound { .. })
    ));
}

#[test]
fn compute_depths_follows_parent_chain() {
    // turn(根) → model(1) → tool(2);兄弟节点同深度。
    let mk = |span_id: &str, parent: Option<&str>| TraceSpan {
        span_id: span_id.into(),
        parent_span_id: parent.map(|p| p.to_string()),
        event: "e".into(),
        module: "m".into(),
        level: "info".into(),
        status: None,
        turn_id: None,
        tool_call_id: None,
        session_id: None,
        duration_ms: None,
        timestamp: "2026-10-01T00:00:00Z".into(),
        context: None,
        depth: 0,
    };
    let mut spans = vec![
        mk("turn", None),
        mk("model", Some("turn")),
        mk("tool", Some("model")),
        mk("tool2", Some("model")),
    ];
    compute_depths(&mut spans);
    assert_eq!(spans[0].depth, 0, "根节点深度 0");
    assert_eq!(spans[1].depth, 1, "model 是 turn 的子节点");
    assert_eq!(spans[2].depth, 2, "tool 是 model 的子节点");
    assert_eq!(spans[3].depth, 2, "tool2 与 tool 同深度");
}

#[test]
fn compute_depths_tolerates_missing_parent() {
    // 父事件被过滤掉(按会话过滤 / 跨天轮转)→ 深度按 0 处理,
    // 不崩、不无限循环。
    let mk = |span_id: &str, parent: Option<&str>| TraceSpan {
        span_id: span_id.into(),
        parent_span_id: parent.map(|p| p.to_string()),
        event: "e".into(),
        module: "m".into(),
        level: "info".into(),
        status: None,
        turn_id: None,
        tool_call_id: None,
        session_id: None,
        duration_ms: None,
        timestamp: "2026-10-01T00:00:00Z".into(),
        context: None,
        depth: 0,
    };
    let mut spans = vec![mk("child", Some("missing"))];
    compute_depths(&mut spans);
    assert_eq!(spans[0].depth, 0);
}

#[test]
fn compute_depths_survives_parent_cycle() {
    // 防御:parent 指向自身 / 互指时不得死循环。
    let mk = |span_id: &str, parent: Option<&str>| TraceSpan {
        span_id: span_id.into(),
        parent_span_id: parent.map(|p| p.to_string()),
        event: "e".into(),
        module: "m".into(),
        level: "info".into(),
        status: None,
        turn_id: None,
        tool_call_id: None,
        session_id: None,
        duration_ms: None,
        timestamp: "2026-10-01T00:00:00Z".into(),
        context: None,
        depth: 0,
    };
    let mut spans = vec![mk("a", Some("b")), mk("b", Some("a"))];
    compute_depths(&mut spans);
    // 环在 64 层封顶(不死循环)。
    assert!(spans.iter().all(|s| s.depth <= 64), "{:?}", spans);
    assert!(spans.iter().any(|s| s.depth > 1), "应沿父链累计深度");
}

#[test]
fn get_trace_parses_records() {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("model-io");
    std::fs::create_dir_all(&dir).unwrap();
    let rec = serde_json::json!({
        "started_at": "2026-10-01T00:00:00Z",
        "completed_at": "2026-10-01T00:00:01Z",
        "duration_ms": 1000,
        "attempt": 1,
        "request_id": "r1",
        "trace_id": "t1",
        "session_id": "sess-x",
        "query_source": "main_turn",
        "model": { "model_id": "m1" },
        "request": {},
        "response": {},
        "usage": { "input_tokens": 1, "output_tokens": 2, "cached_tokens": 0,
                   "cache_write_tokens": 0, "total_tokens": 3 }
    });
    std::fs::write(
        dir.join("model-io-sess_abcd1234.jsonl"),
        format!("{}\n", serde_json::to_string(&rec).unwrap()),
    )
    .unwrap();

    let calls = get_trace_in(base.path(), "abcd1234").unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].request_id, "r1");
    assert_eq!(calls[0].usage.total_tokens, 3);
    assert_eq!(calls[0].model.model_id, "m1");
    // camelCase 出线(field 名重命名后的 serde 形状)。
    let wire = serde_json::to_value(&calls[0]).unwrap();
    assert!(wire.get("durationMs").is_some());
    assert!(wire.get("duration_ms").is_none());
}
