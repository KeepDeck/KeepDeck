//! Tokenize without building a browser DOM. Build a new document with no
//! original URL, navigation target, executable element or event attribute.
use super::{css, resources::Resources, Document, Error, Request, Result};
use crate::domain::{page, State};
use html5ever::tokenizer::{
    states::RawKind, BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer,
};
use std::cell::RefCell;
use std::path::Path;

pub(super) fn render(request: &Request, doc: &Document, text: String) -> Result<String> {
    let State::Reading(binding) = &request.state else {
        return Err(Error::Denied);
    };
    let builder = Builder {
        base: Path::new(&request.path),
        resources: Resources::new(request, doc, binding),
        out: page::HEAD.into(),
        stack: Vec::new(),
        raw: None,
        omitted: None,
        nodes: 0,
        in_text: false,
        failure: None,
        emitted: false,
    };
    let input = BufferQueue::default();
    let tok = Tokenizer::new(Sink(RefCell::new(builder)), Default::default());
    // html5ever checks each attribute against preceding names in the tag.
    // Bound a still-unfinished token before it can hold a document's worth
    // of attributes. Ordinary text arrives as character tokens per chunk.
    let mut remaining = text.as_str();
    let mut silent = 0;
    while !remaining.is_empty() {
        request.check()?;
        let (part, tail) = remaining.split_at(remaining.floor_char_boundary(2048));
        remaining = tail;
        input.push_back(part.into());
        let _ = tok.feed(&input);
        let mut builder = tok.sink.0.borrow_mut();
        if let Some(error) = builder.failure {
            return Err(error);
        }
        if std::mem::take(&mut builder.emitted) {
            silent = 0;
        } else {
            silent += part.len();
            if silent >= 8192 {
                return Err(Error::TooLarge);
            }
        }
    }
    tok.end();
    let mut page = tok.sink.0.into_inner();
    if let Some(error) = page.failure {
        return Err(error);
    }
    page.close(0);
    page.out.push_str("</html>");
    page.resources.finish()?;
    Ok(page.out)
}

struct Builder<'a> {
    base: &'a Path,
    resources: Resources<'a>,
    out: String,
    stack: Vec<String>,
    raw: Option<(String, Option<String>)>,
    omitted: Option<(String, usize)>,
    nodes: usize,
    in_text: bool,
    failure: Option<Error>,
    emitted: bool,
}
struct Sink<'a>(RefCell<Builder<'a>>);

impl TokenSink for Sink<'_> {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut builder = self.0.borrow_mut();
        if builder.failure.is_some() {
            return TokenSinkResult::Continue;
        }
        if !matches!(token, Token::ParseError(_)) {
            builder.emitted = true;
        }
        match builder.token(token) {
            Ok(action) if builder.out.len() <= page::MAX_OUTPUT => return action,
            Ok(_) => builder.failure = Some(Error::TooLarge),
            Err(error) => builder.failure = Some(error),
        }
        TokenSinkResult::Continue
    }
}

fn escape(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

fn attribute<'a>(tag: &'a Tag, key: &str) -> Option<&'a str> {
    tag.attrs
        .iter()
        .find(|a| a.name.local.as_ref() == key)
        .map(|a| a.value.as_ref())
}

fn screen_style(tag: &Tag) -> bool {
    use cssparser::{Delimiter, ParseError, Parser, ParserInput};

    let disabled = attribute(tag, "disabled").is_some();
    let media = attribute(tag, "media").unwrap_or_default().trim();
    if media.is_empty() {
        return page::screen_style(disabled, None);
    }
    // CSS commas separate independent queries only at the top level.
    let mut input = ParserInput::new(media);
    let mut parser = Parser::new(&mut input);
    while !parser.is_exhausted() {
        let medium: std::result::Result<_, ParseError<'_, ()>> =
            parser.parse_until_after(Delimiter::Comma, |query| {
                // The identifier itself: a source slice would keep the
                // comments the parser skips on the way to it.
                let kind = query.expect_ident_cloned()?;
                query.expect_exhausted()?;
                Ok(kind)
            });
        if medium.is_ok_and(|kind| page::screen_style(disabled, Some(&kind))) {
            return true;
        }
    }
    false
}

impl Builder<'_> {
    fn count(&mut self) -> Result<()> {
        self.nodes += 1;
        if self.nodes > page::MAX_NODES {
            return Err(Error::TooLarge);
        }
        Ok(())
    }

    fn token(&mut self, token: Token) -> Result<TokenSinkResult<()>> {
        let next = TokenSinkResult::Continue;
        let tag = match token {
            Token::TagToken(tag) => tag,
            Token::CharacterTokens(text) => {
                if let Some((_, css)) = &mut self.raw {
                    if let Some(raw) = css {
                        raw.push_str(&text)
                    }
                } else if self.omitted.is_none() {
                    if !self.in_text {
                        self.count()?;
                        self.in_text = true
                    }
                    escape(&mut self.out, &text);
                }
                return Ok(next);
            }
            _ => return Ok(next),
        };
        self.in_text = false;
        let name = tag.name.as_ref();
        let start = tag.kind == TagKind::StartTag;
        if let Some((raw, _)) = &self.raw {
            if !start && name == raw {
                if let Some((_, Some(css))) = self.raw.take() {
                    self.style(self.base, &css)
                }
            }
            return Ok(next);
        }
        if let Some((skip, depth)) = &mut self.omitted {
            if skip == name {
                if start && !tag.self_closing {
                    *depth += 1
                }
                if !start {
                    *depth -= 1;
                    if *depth == 0 {
                        self.omitted = None
                    }
                }
            }
            return Ok(next);
        }
        if !start {
            if let Some(index) = self.stack.iter().rposition(|open| open == name) {
                self.close(index)
            }
            return Ok(next);
        }
        self.count()?;
        match name {
            "script" | "style" | "title" | "textarea" | "iframe" | "noscript" | "xmp" => {
                let css = (name == "style" && screen_style(&tag)).then(String::new);
                self.raw = Some((name.into(), css));
                return Ok(TokenSinkResult::RawData(RawKind::Rawtext));
            }
            "svg" | "math" | "object" | "template" | "video" | "audio" | "canvas" => {
                if !tag.self_closing {
                    self.omitted = Some((name.into(), 1))
                }
            }
            "link" => {
                if screen_style(&tag)
                    && attribute(&tag, "rel").is_some_and(|rel| rel.eq_ignore_ascii_case("stylesheet"))
                {
                    if let Some((path, css)) = attribute(&tag, "href")
                        .and_then(|href| self.resources.stylesheet(self.base, href))
                    {
                        self.style(&path, &css)
                    }
                }
            }
            _ if page::element(name) => self.element(name, &tag)?,
            _ => {}
        }
        Ok(next)
    }

    fn style(&mut self, base: &Path, text: &str) {
        let styles = css::stylesheet(text, |src| self.resources.image(base, src));
        if !styles.is_empty() {
            self.out.push_str("<style>");
            self.out.push_str(&styles);
            self.out.push_str("</style>");
        }
    }

    fn element(&mut self, name: &str, tag: &Tag) -> Result<()> {
        if self.stack.len() >= page::MAX_DEPTH {
            return Err(Error::TooLarge);
        }
        self.out.push('<');
        self.out.push_str(name);
        for key in [
            "class", "id", "title", "alt", "width", "height", "dir", "lang",
        ] {
            let Some(value) = attribute(tag, key) else {
                continue;
            };
            if matches!(key, "width" | "height") && !value.parse::<u16>().is_ok_and(|n| n <= 8192) {
                continue;
            }
            self.out.push(' ');
            self.out.push_str(key);
            self.out.push_str("=\"");
            escape(&mut self.out, value);
            self.out.push('"');
        }
        if let Some(style) = attribute(tag, "style") {
            let base = self.base;
            let safe = css::inline(style, |src| self.resources.image(base, src));
            if !safe.is_empty() {
                self.out.push_str(" style=\"");
                escape(&mut self.out, &safe);
                self.out.push('"');
            }
        }
        if name == "img" {
            if let Some(data) =
                attribute(tag, "src").and_then(|src| self.resources.image(self.base, src))
            {
                self.out.push_str(" src=\"");
                self.out.push_str(&data);
                self.out.push('"');
            }
        }
        self.out.push('>');
        if !matches!(name, "img" | "hr" | "br" | "wbr") {
            self.stack.push(name.into())
        }
        Ok(())
    }

    fn close(&mut self, index: usize) {
        for name in self.stack.drain(index..).rev() {
            self.out.push_str("</");
            self.out.push_str(&name);
            self.out.push('>');
        }
    }
}
