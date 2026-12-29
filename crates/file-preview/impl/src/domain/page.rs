//! Only these stationary elements and presentation properties can reach
//! the HTML serializer. There is no generic copy of attributes or styles.
use super::{PreviewFailure, TEXT_LIMIT};

pub const HEAD: &str = concat!(
    "<!doctype html><html><head>",
    "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; ",
    "base-uri 'none'; form-action 'none'; script-src 'none'; connect-src 'none'; ",
    "frame-src 'none'; object-src 'none'; img-src data:; style-src 'unsafe-inline'\">",
    "<meta charset=\"utf-8\"><style>img{max-width:100%;height:auto}body{overflow-wrap:anywhere}</style>",
    "</head>"
);

pub const MAX_NODES: usize = 10_000;
pub const MAX_DEPTH: usize = 64;
pub const MAX_RESOURCES: usize = 24;
pub const MAX_DATA: usize = 32 * 1024 * 1024;
pub const MAX_OUTPUT: usize = MAX_DATA + 6 * TEXT_LIMIT as usize;

pub fn document(path: &str, size: u64, bytes: Vec<u8>) -> Result<String, PreviewFailure> {
    let ext = path.rsplit_once('.').map(|(_, x)| x).unwrap_or_default();
    if !ext.eq_ignore_ascii_case("html") && !ext.eq_ignore_ascii_case("htm") {
        return Err(PreviewFailure::Unsupported);
    }
    if size > TEXT_LIMIT {
        return Err(PreviewFailure::TooLarge);
    }
    super::text::decode_text(bytes, false)
        .text
        .ok_or(PreviewFailure::Invalid)
}

/// Unsupported media conditions must never become unconditional rules.
pub fn screen_style(media: Option<&str>, disabled: bool) -> bool {
    if disabled {
        return false;
    }
    let media = media.unwrap_or_default().trim();
    let mut applies = media.is_empty();
    for kind in media.split(',').map(str::trim) {
        if !kind.bytes().all(|c| c.is_ascii_alphabetic()) {
            return false;
        }
        applies |= kind.eq_ignore_ascii_case("screen") || kind.eq_ignore_ascii_case("all");
    }
    applies
}

pub fn element(name: &str) -> bool {
    matches!(
        name,
        "body"
            | "header"
            | "footer"
            | "main"
            | "aside"
            | "article"
            | "section"
            | "nav"
            | "p"
            | "div"
            | "span"
            | "blockquote"
            | "pre"
            | "code"
            | "samp"
            | "kbd"
            | "var"
            | "b"
            | "i"
            | "strong"
            | "em"
            | "u"
            | "s"
            | "del"
            | "ins"
            | "small"
            | "mark"
            | "sup"
            | "sub"
            | "abbr"
            | "cite"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "dl"
            | "dt"
            | "dd"
            | "table"
            | "caption"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "figure"
            | "figcaption"
            | "time"
            | "address"
            | "br"
            | "hr"
            | "wbr"
            | "img"
            | "a"
    )
}

pub fn property(name: &str) -> bool {
    matches!(
        name,
        "color"
            | "background"
            | "background-color"
            | "background-image"
            | "background-size"
            | "background-position"
            | "background-repeat"
            | "font-size"
            | "font-family"
            | "font-style"
            | "font-weight"
            | "line-height"
            | "letter-spacing"
            | "text-align"
            | "text-decoration"
            | "text-transform"
            | "white-space"
            | "word-break"
            | "overflow-wrap"
            | "vertical-align"
            | "display"
            | "box-sizing"
            | "border-collapse"
            | "border-spacing"
            | "border"
            | "border-radius"
            | "border-color"
            | "border-style"
            | "border-width"
            | "border-left"
            | "border-right"
            | "border-top"
            | "border-bottom"
            | "margin"
            | "margin-left"
            | "margin-right"
            | "margin-top"
            | "margin-bottom"
            | "padding"
            | "padding-top"
            | "padding-bottom"
            | "padding-left"
            | "padding-right"
            | "width"
            | "min-width"
            | "max-width"
            | "height"
            | "min-height"
            | "max-height"
            | "flex"
            | "flex-wrap"
            | "flex-direction"
            | "justify-content"
            | "align-items"
            | "gap"
            | "list-style-type"
            | "object-fit"
            | "opacity"
    )
}

// No attributes, pseudo-classes, escapes or combinator chains. Bound selector
// complexity independently of input size before passing it on to WebKit.
pub fn selector(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.split(',').count() <= 8
        && value
            .split(',')
            .all(|s| s.split_ascii_whitespace().count() <= 4)
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || b"-_.#*,".contains(&c))
}
