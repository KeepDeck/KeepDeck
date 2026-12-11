//! Bytes as the conformance files write them. The one copy: the tables'
//! readers (`keys_rows.rs`) and the diff-run include it with `#[path]`.

/// Bytes written as lowercase hex.
pub fn unhex(text: &str) -> Vec<u8> {
    assert!(text.len().is_multiple_of(2), "whole bytes: {text}");
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).expect("hex"))
        .collect()
}
