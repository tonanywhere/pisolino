use super::*;
use crate::adapter::pi::tests::{snapshot, wire_snapshot};

#[test]
fn pi_decoder_accepts_partial_and_multiple_lines_but_bounds_each_record() {
    let first = wire_snapshot(&snapshot(
        1,
        "one",
        Some("/tmp/one.jsonl"),
        Some(true),
        Some(false),
    ));
    let second = wire_snapshot(&snapshot(
        2,
        "two",
        Some("/tmp/two.jsonl"),
        Some(true),
        Some(false),
    ));
    let mut decoder = PiDecoder::new();
    let split = first.len() / 2;
    assert!(decoder.push(&first[..split]).unwrap().is_empty());
    let mut remainder = first[split..].to_vec();
    remainder.push(b'\n');
    remainder.extend_from_slice(&second);
    remainder.push(b'\n');
    let records = decoder.push(&remainder).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].seq, Some(1));
    assert_eq!(records[1].seq, Some(2));

    let oversized = vec![b'x'; MAX_RECORD_BYTES + 1];
    assert!(decoder.push(&oversized).is_err());
}

#[test]
fn pi_decoder_accepts_the_exact_wire_snapshot() {
    let wire = br#"{"version":1,"type":"snapshot","seq":7,"auth":"secret","session_id":"session","session_file":"/tmp/session.jsonl","cwd":"/tmp","saved_history":true,"busy":false}"#;
    let mut decoder = PiDecoder::new();
    let mut line = wire.to_vec();
    line.push(b'\n');
    let records = decoder.push(&line).unwrap();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.version, Some(PI_PROTOCOL_VERSION));
    assert_eq!(record.record_type.as_deref(), Some("snapshot"));
    assert_eq!(record.seq, Some(7));
    assert_eq!(record.token.as_deref(), Some("secret"));
    assert_eq!(record.session_id.as_deref(), Some("session"));
    assert_eq!(record.session_file.as_deref(), Some("/tmp/session.jsonl"));
    assert_eq!(record.cwd.as_deref(), Some("/tmp"));
    assert_eq!(record.saved_history, Some(true));
    assert_eq!(record.busy, Some(false));
}

#[test]
fn pi_decoder_pins_record_boundaries_and_field_typing() {
    let record = snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
    );

    let mut exact = wire_snapshot(&record);
    exact.resize(MAX_RECORD_BYTES, b' ');
    assert_eq!(exact.len(), MAX_RECORD_BYTES);
    exact.push(b'\n');
    let mut decoder = PiDecoder::new();
    assert_eq!(decoder.push(&exact).unwrap().len(), 1);

    let mut over_cap = vec![b'x'; MAX_RECORD_BYTES + 1];
    over_cap.push(b'\n');
    let mut decoder = PiDecoder::new();
    assert!(decoder.push(&over_cap).is_err());
    let mut valid = wire_snapshot(&record);
    valid.push(b'\n');
    assert!(decoder.push(&valid).is_err());

    for payload in [&b"{not-json}\n"[..], &b"[]\n"[..]] {
        let mut decoder = PiDecoder::new();
        assert!(decoder.push(payload).is_err());
    }

    let mut decoder = PiDecoder::new();
    let mut crlf = wire_snapshot(&record);
    crlf.extend_from_slice(b"\r\n\n");
    let records = decoder.push(&crlf).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].seq, Some(1));

    let nulls = br#"{"version":1,"type":"snapshot","seq":1,"auth":"secret","session_id":"s","session_file":null,"cwd":"/tmp","saved_history":"true","busy":null}"#;
    let mut decoder = PiDecoder::new();
    let mut line = nulls.to_vec();
    line.push(b'\n');
    let records = decoder.push(&line).unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].session_file, None);
    assert_eq!(records[0].saved_history, None);
    assert_eq!(records[0].busy, None);
}
