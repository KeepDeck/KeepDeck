use super::encode_paste;

#[test]
fn each_break_becomes_one_cr() {
    // `\r?\n`: a CR before a LF goes with it; one before a CR stays.
    assert_eq!(encode_paste("\r\r\n\n", false), b"\r\r\r");
}

#[test]
fn an_end_marker_inside_is_not_filtered() {
    assert_eq!(
        encode_paste("x\x1b[201~y", true),
        b"\x1b[200~x\x1b[201~y\x1b[201~"
    );
}

#[test]
fn empty_paste_bracketed_is_the_brackets() {
    assert_eq!(encode_paste("", true), b"\x1b[200~\x1b[201~");
    assert_eq!(encode_paste("", false), b"");
}

#[test]
fn text_is_utf8() {
    assert_eq!(encode_paste("é漢🙂", false), "é漢🙂".as_bytes());
}
