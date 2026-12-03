use super::*;

#[test]
fn base64_decode_known_vectors() {
    assert_eq!(base64_decode("SGVsbG8="), Some(b"Hello".to_vec()));
    assert_eq!(base64_decode(""), Some(Vec::new()));
    assert_eq!(base64_decode("!!!"), None);
}

#[test]
fn base64_decode_matches_encoder() {
    let bytes = "图片图片".as_bytes();
    let encoded = base64_encode(bytes);
    assert_eq!(base64_decode(&encoded), Some(bytes.to_vec()));
}

#[test]
fn normalize_converts_data_url_to_bytes() {
    let v = serde_json::json!({
        "op": { "type": "user_input", "items": [
            { "type": "text", "text": "看图" },
            { "type": "image", "data": "data:image/png;base64,SGVsbG8=", "mime_type": "image/png" },
            { "type": "image", "data": "QQ==", "mime_type": "image/jpeg" }
        ]}
    });
    let out = normalize_image_data(v).unwrap();
    let items = out["op"]["items"].as_array().unwrap();
    assert_eq!(
        items[1]["data"],
        serde_json::json!([72u8, 101, 108, 108, 111])
    );
    assert_eq!(items[2]["data"], serde_json::json!([65u8]));
    assert_eq!(items[0]["text"], "看图");
}

#[test]
fn normalize_rejects_bad_base64() {
    let v = serde_json::json!({ "type": "image", "data": "!!not-base64!!" });
    assert!(normalize_image_data(v).is_err());
}

#[test]
fn parse_permission_mode_round_trip() {
    assert_eq!(parse_permission_mode("auto").unwrap(), PermissionMode::Auto);
    assert_eq!(
        parse_permission_mode("prompt").unwrap(),
        PermissionMode::Prompt
    );
    assert_eq!(parse_permission_mode("deny").unwrap(), PermissionMode::Deny);
    assert_eq!(parse_permission_mode("plan").unwrap(), PermissionMode::Plan);
    assert_eq!(
        parse_permission_mode("accept_edits").unwrap(),
        PermissionMode::AcceptEdits
    );
    assert_eq!(
        parse_permission_mode("bubble").unwrap(),
        PermissionMode::Bubble
    );
    assert_eq!(
        parse_permission_mode("bypass").unwrap(),
        PermissionMode::Bypass
    );
    assert!(parse_permission_mode("wat").is_err());
}

#[test]
fn parse_steering_priority_round_trip() {
    assert_eq!(
        parse_steering_priority("now").unwrap(),
        SteeringPriorityMirror::Now
    );
    assert_eq!(
        parse_steering_priority("Attachment").unwrap(),
        SteeringPriorityMirror::Attachment
    );
    assert!(parse_steering_priority("urgent").is_err());
}

#[test]
fn review_decision_serde_round_trip() {
    let approve = serde_json::from_str::<ReviewDecision>("\"approve\"").unwrap();
    assert!(matches!(approve, ReviewDecision::Approve));
    let deny =
        serde_json::from_str::<ReviewDecision>(r#"{"deny":{"reason":"too risky"}}"#).unwrap();
    assert!(matches!(deny, ReviewDecision::Deny { .. }));
    assert!(serde_json::from_str::<ReviewDecision>("\"Approve\"").is_err());
}
