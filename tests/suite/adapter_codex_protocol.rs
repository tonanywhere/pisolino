use crate::adapter::codex::protocol::*;
use serde_json::Value;

#[test]
fn selective_parser_keeps_duplicate_last_values_and_ignores_large_unknowns() {
    let text = format!(
        r#"{{"junk":[{}0],"method":null,"method":"turn/completed","params":{{"threadId":7,"threadId":"t"}}}}"#,
        "0,".repeat(10000)
    );
    let message = parse(&text).unwrap();
    assert_eq!(message.method.as_deref(), Some("turn/completed"));
    assert_eq!(message.params.thread_id.as_deref(), Some("t"));
}

#[test]
fn malformed_trailing_json_is_rejected() {
    assert!(parse(r#"{"method":"turn/completed"} trailing"#).is_err());
}
#[test]
fn explicit_null_method_remains_present() {
    let message = parse(r#"{"id":null,"method":null}"#).unwrap();
    assert!(message.method_present);
    assert_eq!(message.method, None);
    assert_eq!(message.id.as_deref(), Some("null"));
}
#[test]
fn ignored_body_acceptance_matches_serde_json_value() {
    // Root plus 126 nested arrays is 127 containers; one more exceeds serde_json's limit.
    const DEPTH_126: &str = concat!(
        r#"{"ignored":"#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[["#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]}"#,
    );
    const DEPTH_127: &str = concat!(
        r#"{"ignored":"#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[[["#,
        r#"[[[[[[[[[[[[[[["#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]]"#,
        r#"]]]]]]]]]]]]]]]"#,
    );
    let fixtures = [
        ("ignored depth below limit", DEPTH_126, true),
        ("ignored depth over limit", DEPTH_127, false),
        (
            "ignored lone leading surrogate",
            r#"{"ignored":"\uD800"}"#,
            false,
        ),
        (
            "ignored trailing surrogate",
            r#"{"ignored":"\uDC00"}"#,
            false,
        ),
        ("ignored numeric overflow", r#"{"ignored":1e400}"#, false),
        (
            "wrong-typed nested ignored objects",
            r#"{"params":{"thread":{"status":{"type":{"nested":true}},"turns":{"nested":{"wrong":[null]}}}}}"#,
            true,
        ),
        ("trailing garbage", r#"{"ignored":null} trailing"#, false),
        (
            "duplicate keys",
            r#"{"method":"first","method":"second"}"#,
            true,
        ),
        ("scalar null root", "null", true),
        ("scalar boolean root", "true", true),
        ("scalar number root", "-1", true),
        ("scalar string root", r#""root""#, true),
    ];
    for (label, text, expected) in fixtures {
        let value_accepts = serde_json::from_str::<Value>(text).is_ok();
        let parser_accepts = parse(text).is_ok();
        assert_eq!(value_accepts, expected, "{label}: serde_json::Value");
        assert_eq!(parser_accepts, expected, "{label}: selective parser");
        assert_eq!(parser_accepts, value_accepts, "{label}: parser differs");
    }
}

#[test]
fn permission_rewrite_injects_missing_and_null_params() {
    let cases = [
        (
            r#"{"unknown":1,"method":"thread/start"}"#,
            r#"{"unknown":1,"method":"thread/start","params":{"permissions":"workspace_write","sandbox":null}}"#,
        ),
        (
            r#"{"unknown":1,"method":"thread/start","params":null}"#,
            r#"{"unknown":1,"method":"thread/start","params":{"permissions":"workspace_write","sandbox":null}}"#,
        ),
    ];
    for (input, expected) in cases {
        let output = rewrite_permissions(input, "workspace_write").unwrap();
        assert_eq!(output, expected);
        assert!(!parse(&output).unwrap().params.permissions_null);
    }
}

#[test]
fn permission_rewrite_preserves_escaped_keys_and_last_duplicate_params() {
    let input = r#"{"before":1,"\u0070arams":{"\u0070ermissions":null,"\u0073andbox":{"keep":true}},"params":null,"after":2}"#;
    let output = rewrite_permissions(input, "workspace_write").unwrap();
    assert_eq!(
        output,
        r#"{"before":1,"\u0070arams":{"\u0070ermissions":null,"\u0073andbox":{"keep":true}},"params":{"permissions":"workspace_write","sandbox":null},"after":2}"#
    );
    assert!(!parse(&output).unwrap().params.permissions_null);
}
