use super::Utf8;
use crate::parser::{ident, Action, Flow, Parser};

/// What `bytes` decode to, in one chunk.
fn decode(bytes: &[u8]) -> String {
    decode_chunks(&[bytes])
}

/// What `chunks` decode to, one decoder across them.
fn decode_chunks(chunks: &[&[u8]]) -> String {
    let mut utf8 = Utf8::default();
    chunks
        .iter()
        .flat_map(|chunk| chunk.iter())
        .filter_map(|&byte| utf8.push(byte))
        .collect()
}

#[test]
fn invalid_lead_is_dropped_and_next_byte_reread() {
    assert_eq!(decode(&[0xFF, b'a']), "a");
    assert_eq!(decode(&[0x80, b'a']), "a");
    assert_eq!(decode(&[0xF8, 0xE2, 0x82, 0xAC]), "€");
}

#[test]
fn truncated_sequence_then_ascii_keeps_ascii() {
    assert_eq!(decode(&[0xE2, 0x82, b'a']), "a");
    assert_eq!(decode(&[0xF0, 0x9F, 0xE2, 0x82, 0xAC]), "€");
}

#[test]
fn overlong_and_surrogates_are_dropped() {
    assert_eq!(decode(&[0xC0, 0x80, b'a']), "a");
    assert_eq!(decode(&[0xE0, 0x80, 0x80, b'a']), "a");
    assert_eq!(decode(&[0xED, 0xA0, 0x80, b'a']), "a");
    assert_eq!(decode(&[0xF4, 0x90, 0x80, 0x80, b'a']), "a");
    assert_eq!(decode(&[0xF0, 0x80, 0x80, 0x80, b'a']), "a");
}

#[test]
fn bom_is_dropped() {
    assert_eq!(decode(&[0xEF, 0xBB, 0xBF, b'a']), "a");
}

#[test]
fn sequence_split_across_chunks_decodes_once() {
    assert_eq!(decode_chunks(&[&[0xE2], &[0x82], &[0xAC, b'a']]), "€a");
    assert_eq!(decode_chunks(&[&[0xF0, 0x9F], &[0x98, 0x80]]), "😀");
}

#[test]
fn sequence_split_after_0x80_decodes() {
    assert_eq!(decode_chunks(&[&[0xE2, 0x80], &[0xA6, 0x41]]), "…A");
}

/// The actions `bytes` make, as text: a print's code points or a CSI's
/// ident.
fn actions(bytes: &[u8]) -> Vec<String> {
    let mut seen = Vec::new();
    let _ = Parser::new().advance(bytes, |action| {
        seen.push(match action {
            Action::Print(chars) => chars.iter().collect(),
            Action::PrintAscii(run) => run.iter().map(|&byte| char::from(byte)).collect(),
            Action::Csi { ident, .. } => format!("csi {ident:x}"),
            other => format!("{other:?}"),
        });
        Flow::Continue
    });
    seen
}

#[test]
fn raw_c1_byte_is_not_a_control() {
    assert_eq!(actions(&[0x9B, 0x41]), ["A"]);
}

#[test]
fn utf8_encoded_c1_is_a_control() {
    assert_eq!(
        actions(&[0xC2, 0x9B, 0x41]),
        [format!("csi {:x}", ident(b"", b'A'))]
    );
}
