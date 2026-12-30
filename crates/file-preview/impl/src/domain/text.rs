use serde::Serialize;
use ts_rs::TS;

/// One file's contents. Text is decoded UTF-8 (`text: None` when the file is
/// binary — a NUL byte or invalid UTF-8), so the common code-viewer path
/// carries a plain string across the wire rather than a byte array. `size` is
/// the file's FULL length; `truncated` says something remains BEYOND what came
/// back; `read_bytes` says how many bytes this read produced — and how many the
/// TEXT holds, which is the same thing except when the read split a multi-byte
/// character: the dangling stub is dropped and `read_bytes` drops with it, so
/// the number always describes the text actually handed over.
///
/// With an `offset`, `read_bytes` measures the WINDOW, not the file: it counts
/// from `offset`, so `offset + read_bytes` is where the next window starts and
/// `truncated` means "that position is not the end". Anchoring it to the file
/// instead would make every window past the first report a length it did not
/// return, and the incompleteness mark would fire on every chunk of a file
/// being read in full.
///
/// `read_bytes` is REPORTED rather than left for the caller to infer. A caller
/// knows only what it asked for, and the ask is clamped here — so inferring
/// would overstate the read for exactly the callers who asked above the
/// ceiling. The enforcer says what it actually did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "filePreview/")]
#[serde(rename_all = "camelCase")]
pub struct FsFile {
    pub path: String,
    pub text: Option<String>,
    pub is_binary: bool,
    #[ts(type = "number")]
    pub size: u64,
    pub truncated: bool,
    #[ts(type = "number")]
    pub read_bytes: u64,
}

/// Bytes read from a file, as a reader receives them.
pub struct Decoded {
    pub text: Option<String>,
    pub is_binary: bool,
    /// How many of the bytes the text holds — all of them, unless a cut
    /// character's stub was dropped (see below).
    pub read_bytes: u64,
}

/// Whether `buf` is text, and the text. `truncated` says the read stopped
/// because WE stopped it — the file's own working-tree read, or a stored
/// file git capped (`project_git_file_at`); the one rule for both.
pub fn decode_text(buf: Vec<u8>, truncated: bool) -> Decoded {
    let mut read_bytes = buf.len() as u64;
    // Binary detection, the git heuristic: a NUL byte means binary. Otherwise
    // try to decode UTF-8; invalid bytes are binary too (can't render as text).
    //
    // ONE exception, and it is about OUR cut rather than the file: a read
    // stopped at the cap can land in the middle of a multi-byte character, and
    // the dangling bytes are ours. Dropping the whole text for them turns a
    // 10 MB conversation into "binary file" — the worst answer available,
    // because it is not "less" but "nothing".
    //
    // BOTH guards are load-bearing, and each blocks a lie the other would let
    // through. `error_len() == None` means the sequence ran out of INPUT
    // rather than being wrong; `Some` is a genuinely bad byte, and rescuing
    // that would let a corrupt file masquerade as a merely truncated one.
    // `truncated` means the input ended because WE stopped it; a file read
    // whole that ends mid-sequence is malformed on its own, and rescuing it
    // would hand back text with `truncated: false` — no shortfall, no mark,
    // a silent loss where today's `is_binary` at least shouts.
    //
    // The NUL branch above is untouched on purpose: a NUL byte says what the
    // file IS, and this fixes what our READ did.
    let (text, is_binary) = if buf.contains(&0) {
        (None, true)
    } else {
        match String::from_utf8(buf) {
            Ok(text) => (Some(text), false),
            Err(e) if truncated && e.utf8_error().error_len().is_none() => {
                let keep = e.utf8_error().valid_up_to();
                let mut bytes = e.into_bytes();
                bytes.truncate(keep);
                // `read_bytes` marks where the RETURNED TEXT stops, so the
                // dropped stub leaves with it: a shortfall computed from a
                // length the text does not have would be false by exactly the
                // bytes we just refused to guess about.
                read_bytes = keep as u64;
                // A second validation pass, on the rare branch only: the
                // common path moves `buf` into the String with one check and
                // no copy, and paying re-validation here buys a safe `expect`
                // instead of an unchecked conversion. It cannot fire —
                // `valid_up_to()` is by definition the length of the longest
                // valid prefix.
                let text = String::from_utf8(bytes)
                    .expect("valid_up_to() bounds the longest valid prefix");
                (Some(text), false)
            }
            Err(_) => (None, true),
        }
    };
    Decoded {
        text,
        is_binary,
        read_bytes,
    }
}
