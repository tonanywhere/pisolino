use super::{classify, focus_change, Focus, Verdict::*};

#[test]
fn enter_wakes() {
    assert_eq!(classify(b"\r", false), Wake);
}

#[test]
fn space_wakes() {
    assert_eq!(classify(b" ", false), Wake);
}

#[test]
fn letter_wakes() {
    assert_eq!(classify(b"x", false), Wake);
}

#[test]
fn utf8_letter_wakes() {
    assert_eq!(classify("é".as_bytes(), false), Wake);
}

#[test]
fn ctrl_c_exits() {
    assert_eq!(classify(b"\x03", false), Exit);
}

#[test]
fn ctrl_c_after_letter_exits() {
    assert_eq!(classify(b"x\x03", false), Exit);
}

#[test]
fn ctrl_c_after_report_exits() {
    assert_eq!(classify(b"\x1b[I\x03", false), Exit);
}

#[test]
fn focus_reports_are_ignored() {
    assert_eq!(classify(b"\x1b[I\x1b[O", false), Ignore);
}

#[test]
fn cursor_report_is_ignored() {
    assert_eq!(classify(b"\x1b[12;40R", false), Ignore);
}

#[test]
fn device_attributes_reply_is_ignored() {
    assert_eq!(classify(b"\x1b[?62;22c", false), Ignore);
}

#[test]
fn sgr_mouse_is_ignored() {
    assert_eq!(classify(b"\x1b[<0;10;5M\x1b[<0;10;5m", false), Ignore);
}

#[test]
fn x10_mouse_payload_is_ignored() {
    assert_eq!(classify(b"\x1b[M !!", false), Ignore);
}

#[test]
fn arrows_and_modified_keys_are_ignored() {
    assert_eq!(classify(b"\x1b[A\x1bOB\x1b[1;5C", false), Ignore);
}

#[test]
fn function_keys_are_ignored() {
    assert_eq!(classify(b"\x1bOP\x1b[15~", false), Ignore);
}

#[test]
fn alt_letter_is_ignored() {
    assert_eq!(classify(b"\x1bx", false), Ignore);
}

#[test]
fn osc_with_bel_and_st_is_ignored() {
    assert_eq!(
        classify(b"\x1b]11;rgb:0/0/0\x07\x1b]10;x\x1b\\", false),
        Ignore
    );
}

#[test]
fn dcs_is_ignored() {
    assert_eq!(classify(b"\x1bP1$r0m\x1b\\", false), Ignore);
}

#[test]
fn other_controls_are_ignored() {
    assert_eq!(classify(b"\t\x7f\x00\x9b\xa9", false), Ignore);
}

#[test]
fn report_then_letter_wakes() {
    assert_eq!(classify(b"\x1b[Ix", false), Wake);
}

#[test]
fn split_csi_is_incomplete() {
    assert_eq!(classify(b"\x1b[12;", false), Incomplete);
}

#[test]
fn split_osc_is_incomplete() {
    assert_eq!(classify(b"\x1b]11;rgb", false), Incomplete);
}

#[test]
fn lone_esc_is_incomplete_until_settled() {
    assert_eq!(classify(b"\x1b", false), Incomplete);
}

#[test]
fn settled_lone_esc_wakes() {
    assert_eq!(classify(b"\x1b", true), Wake);
}

#[test]
fn settled_truncated_sequence_is_ignored() {
    assert_eq!(classify(b"\x1b[12;", true), Ignore);
}

#[test]
fn c0_c1_and_beyond_utf8_bytes_are_ignored() {
    assert_eq!(classify(b"\xc0\xc1\xf5\xff", false), Ignore);
}

#[test]
fn utf8_boundary_leads_wake() {
    assert_eq!(classify(b"\xc2", false), Wake);
    assert_eq!(classify(b"\xf4", false), Wake);
}

#[test]
fn settled_trailing_esc_after_a_sequence_wakes() {
    assert_eq!(classify(b"\x1b[A\x1b", true), Wake);
}

#[test]
fn malformed_csi_resumes_scanning() {
    assert_eq!(classify(b"\x1b[\r", false), Wake);
}

#[test]
fn osc_ended_by_esc_esc_backslash_is_ignored() {
    assert_eq!(classify(b"\x1b]0;x\x1b\x1b\\", false), Ignore);
}

#[test]
fn split_ss3_is_incomplete_until_settled() {
    assert_eq!(classify(b"\x1bO", false), Incomplete);
    assert_eq!(classify(b"\x1bO", true), Ignore);
}

#[test]
fn split_x10_mouse_is_incomplete_until_settled() {
    assert_eq!(classify(b"\x1b[M!", false), Incomplete);
    assert_eq!(classify(b"\x1b[M!", true), Ignore);
}

#[test]
fn ctrl_c_inside_osc_exits() {
    assert_eq!(classify(b"\x1b]0;x\x03y\x07", false), Exit);
}

#[test]
fn focus_out_is_reported() {
    assert_eq!(focus_change(b"\x1b[O"), Some(Focus::Out));
}

#[test]
fn focus_in_is_reported() {
    assert_eq!(focus_change(b"\x1b[I"), Some(Focus::In));
}

#[test]
fn later_focus_out_wins() {
    assert_eq!(focus_change(b"\x1b[I\x1b[O"), Some(Focus::Out));
}

#[test]
fn later_focus_in_wins() {
    assert_eq!(focus_change(b"\x1b[O\x1b[I"), Some(Focus::In));
}

#[test]
fn focus_report_after_noise_is_reported() {
    assert_eq!(focus_change(b"x\x1b[O"), Some(Focus::Out));
}

#[test]
fn incomplete_tail_keeps_the_focus_report() {
    assert_eq!(focus_change(b"\x1b[I\x1b["), Some(Focus::In));
}

#[test]
fn focus_report_inside_osc_is_not_reported() {
    assert_eq!(focus_change(b"\x1b]0;\x1b[I\x07"), None);
}

#[test]
fn focus_report_inside_dcs_is_not_reported() {
    assert_eq!(focus_change(b"\x1bP\x1b[I\x1b\\"), None);
}

#[test]
fn focus_report_inside_x10_mouse_payload_is_not_reported() {
    assert_eq!(focus_change(b"\x1b[M\x1b[I!"), None);
}

#[test]
fn focus_report_inside_st_terminated_osc_is_not_reported() {
    assert_eq!(focus_change(b"\x1b]0;\x1b[I\x1b\\"), None);
}

#[test]
fn ss3_is_not_a_focus_report() {
    assert_eq!(focus_change(b"\x1bOI"), None);
}

#[test]
fn split_focus_report_is_not_reported() {
    assert_eq!(focus_change(b"\x1b["), None);
}

#[test]
fn parameterized_csi_is_not_a_focus_report() {
    assert_eq!(focus_change(b"\x1b[2I"), None);
}

#[test]
fn parameterized_cursor_final_is_not_a_focus_report() {
    assert_eq!(focus_change(b"\x1b[1;2O"), None);
}

#[test]
fn private_parameter_final_is_not_a_focus_report() {
    assert_eq!(focus_change(b"\x1b[?1004O"), None);
}

#[test]
fn focus_report_after_an_aborted_csi_is_reported() {
    assert_eq!(focus_change(b"\x1b[\x1b[I"), Some(Focus::In));
}

#[test]
fn input_without_focus_reports_is_none() {
    assert_eq!(focus_change(b"x\x1b[A"), None);
}
