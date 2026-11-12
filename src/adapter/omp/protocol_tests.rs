use super::*;
use crate::adapter::omp::tests::{snapshot, wire_snapshot};

#[test]
fn decoder_accepts_partial_and_multiple_lines_but_bounds_each_record() {
    let first = wire_snapshot(&snapshot(
        1,
        "one",
        Some("/tmp/one.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    let second = wire_snapshot(&snapshot(
        2,
        "two",
        Some("/tmp/two.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    let mut decoder = OmpDecoder::new();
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
