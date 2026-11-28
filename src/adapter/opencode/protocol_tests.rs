use super::*;

const WIRE: &[u8] = b"{\"version\":1,\"type\":\"snapshot\",\"seq\":7,\"auth\":\"abc\",\"session_id\":\"ses_1\",\"cwd\":\"/tmp/p\",\"saved_history\":true,\"busy\":false}\n";

#[test]
fn exact_snapshot_json_decodes() {
    let mut decoder = OpencodeDecoder::new();
    let records = decoder.push(WIRE).unwrap();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.version, Some(1));
    assert_eq!(record.record_type.as_deref(), Some("snapshot"));
    assert_eq!(record.seq, Some(7));
    assert_eq!(record.token.as_deref(), Some("abc"));
    assert_eq!(record.session_id.as_deref(), Some("ses_1"));
    assert_eq!(record.cwd.as_deref(), Some("/tmp/p"));
    assert_eq!(record.saved_history, Some(true));
    assert_eq!(record.busy, Some(false));
}

#[test]
fn null_or_missing_session_id_decodes_to_none() {
    for payload in [
        b"{\"version\":1,\"type\":\"snapshot\",\"seq\":1,\"auth\":\"abc\",\"session_id\":null,\"cwd\":\"/tmp\",\"saved_history\":false,\"busy\":null}\n".as_slice(),
        b"{\"version\":1,\"type\":\"snapshot\",\"seq\":1,\"auth\":\"abc\",\"cwd\":\"/tmp\",\"saved_history\":false,\"busy\":null}\n".as_slice(),
    ] {
        let mut decoder = OpencodeDecoder::new();
        let records = decoder.push(payload).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].session_id, None);
    }
}

#[test]
fn decoder_accepts_partial_and_multiple_lines() {
    let second = WIRE;
    let mut decoder = OpencodeDecoder::new();
    let split = WIRE.len() / 2;
    assert!(decoder.push(&WIRE[..split]).unwrap().is_empty());
    let mut remainder = WIRE[split..].to_vec();
    remainder.extend_from_slice(second);
    let records = decoder.push(&remainder).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].seq, Some(7));
    assert_eq!(records[1].seq, Some(7));
}

#[test]
fn wrong_typed_fields_close_the_decoder() {
    let base = serde_json::json!({
        "version": 1,
        "type": "snapshot",
        "seq": 1,
        "auth": "abc",
        "session_id": "ses_1",
        "cwd": "/tmp",
        "saved_history": true,
        "busy": false,
    });
    let mut cases = Vec::new();
    for value in [
        serde_json::json!("1"),
        serde_json::json!(1.5),
        serde_json::json!(-1),
    ] {
        cases.push(("version", value));
    }
    cases.extend([
        ("type", serde_json::json!(1)),
        ("request_id", serde_json::json!(1)),
        ("seq", serde_json::json!("1")),
        ("seq", serde_json::json!(-1)),
        ("seq", serde_json::json!(1.5)),
        ("auth", serde_json::json!(1)),
        ("session_id", serde_json::json!(123)),
        ("cwd", serde_json::json!(1)),
        ("saved_history", serde_json::json!(1)),
        ("busy", serde_json::json!("false")),
    ]);
    let overloaded: serde_json::Value = serde_json::from_str(
        r#"{"version":1,"type":"snapshot","seq":18446744073709551616,"auth":"abc","session_id":"ses_1","cwd":"/tmp","saved_history":true,"busy":false}"#,
    )
    .unwrap();
    cases.push(("seq", overloaded["seq"].clone()));
    for (field, value) in cases {
        let mut record = base.clone();
        record[field] = value;
        let mut payload = serde_json::to_vec(&record).unwrap();
        payload.push(b'\n');
        let mut decoder = OpencodeDecoder::new();
        assert!(
            decoder.push(&payload).is_err(),
            "{field} = {}",
            record[field]
        );
        assert!(decoder.push(WIRE).is_err(), "{field} left the decoder open");
    }
}

#[test]
fn a_decoder_stays_closed_after_a_bad_record() {
    let mut decoder = OpencodeDecoder::new();
    assert!(decoder.push(b"not-json\n").is_err());
    assert!(decoder.push(WIRE).is_err());
}

#[test]
fn an_empty_object_decodes_as_an_untyped_record() {
    let mut decoder = OpencodeDecoder::new();
    let records = decoder.push(b"{}\n").unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].record_type, None);
}

#[test]
fn oversized_or_invalid_records_close_the_decoder() {
    let mut oversized = OpencodeDecoder::new();
    assert!(oversized.push(&vec![b'x'; MAX_RECORD_BYTES + 1]).is_err());
    assert!(oversized.push(WIRE).is_err());

    let mut invalid = OpencodeDecoder::new();
    assert!(invalid.push(b"not-json\n").is_err());

    let mut not_object = OpencodeDecoder::new();
    assert!(not_object.push(b"[]\n").is_err());
}
