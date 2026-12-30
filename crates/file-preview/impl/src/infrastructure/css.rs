//! Parse CSS before a browser sees it. Only a restricted selector, a known
//! property and a plain value or our own re-encoded image go back out.
use crate::domain::page;
use cssparser::{Delimiter, ParseError, Parser, ParserInput, Token};

pub(super) fn stylesheet(source: &str, mut image: impl FnMut(&str) -> Option<String>) -> String {
    let mut input = ParserInput::new(source);
    let mut parser = Parser::new(&mut input);
    let mut out = String::new();
    // Keep preceding whitespace and comments outside the selector slice.
    parser.skip_whitespace();
    let mut start = parser.position();
    while !parser.is_exhausted() {
        let end = parser.position();
        match parser.next() {
            Ok(Token::CurlyBracketBlock) => {
                let selector = parser.slice(start..end).trim();
                if page::selector(selector) {
                    let block: Result<_, ParseError<'_, ()>> =
                        parser.parse_nested_block(|p| Ok(properties(p, &mut image)));
                    if let Ok(css) = block {
                        if !css.is_empty() {
                            out.push_str(selector);
                            out.push('{');
                            out.push_str(&css);
                            out.push('}');
                        }
                    }
                } else {
                    // Advance past the entire rejected rule, including at-rules.
                    let _: Result<_, ParseError<'_, ()>> = parser.parse_nested_block(|p| {
                        while p.next().is_ok() {}
                        Ok(())
                    });
                }
                parser.skip_whitespace();
                start = parser.position();
            }
            Ok(Token::Semicolon) => {
                parser.skip_whitespace();
                start = parser.position();
            }
            Err(_) => break,
            _ => {}
        }
    }
    out
}

pub(super) fn inline(source: &str, mut image: impl FnMut(&str) -> Option<String>) -> String {
    properties(&mut Parser::new(&mut ParserInput::new(source)), &mut image)
}

fn properties(
    parser: &mut Parser<'_, '_>,
    image: &mut impl FnMut(&str) -> Option<String>,
) -> String {
    let mut out = String::new();
    while !parser.is_exhausted() {
        let result: Result<_, ParseError<'_, ()>> =
            parser.parse_until_after(Delimiter::Semicolon, |p| {
                let name = p.expect_ident_cloned()?.to_ascii_lowercase();
                if !page::property(&name) {
                    return Err(p.new_custom_error(()));
                }
                p.expect_colon()?;
                if matches!(name.as_str(), "background" | "background-image") {
                    if let Ok(url) = p.try_parse(|p| p.expect_url()) {
                        p.expect_exhausted()?;
                        if let Some(data) = image(&url) {
                            out.push_str(&name);
                            out.push_str(":url(");
                            out.push_str(&data);
                            out.push_str(");");
                        }
                        return Ok(());
                    }
                }
                let start = p.position();
                while !p.is_exhausted() {
                    let allowed = match p.next()? {
                        Token::Ident(_) | Token::IDHash(_) | Token::Hash(_) | Token::Comma => true,
                        Token::Number { value, .. } | Token::Dimension { value, .. } => {
                            value.abs() <= 8192.
                        }
                        Token::Percentage { unit_value, .. } => unit_value.abs() <= 100.,
                        _ => false,
                    };
                    if !allowed {
                        return Err(p.new_custom_error(()));
                    }
                }
                // Also exclude raw escapes, comments, markup and function syntax,
                // even where CSS tokenization would have folded them into a name.
                let value = p.slice_from(start).trim();
                if !value.is_empty()
                    && value.len() <= 256
                    && value.bytes().all(|c| {
                        c.is_ascii_alphanumeric()
                            || c.is_ascii_whitespace()
                            || b"-_.#,%".contains(&c)
                    })
                {
                    out.push_str(&name);
                    out.push(':');
                    out.push_str(value);
                    out.push(';');
                }
                Ok(())
            });
        if result.is_err() {
            continue;
        }
    }
    out
}
