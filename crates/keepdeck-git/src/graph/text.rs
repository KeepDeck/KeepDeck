use super::{record, Error};
use regex::bytes::{Regex, RegexBuilder};
use std::io::BufRead;

const WINDOW: usize = 32 * 1024;

pub(super) struct Query {
    literal: Regex,
    prefix: Option<String>,
    overlap: usize,
    window: Vec<u8>,
}

impl Query {
    pub(super) fn new(text: &str, width: usize) -> Result<Self, Error> {
        let literal = RegexBuilder::new(&regex::escape(text))
            .case_insensitive(true)
            .build()
            .map_err(|_| Error::Limit)?;
        let prefix = ((4..=width).contains(&text.len())
            && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase());
        Ok(Self {
            literal,
            prefix,
            // Unicode simple case folding can change the encoded length of
            // each scalar. Keep enough bytes even for a split four-byte scalar.
            overlap: 4 * text.chars().count(),
            window: Vec::with_capacity(WINDOW),
        })
    }

    pub(super) fn matches(&mut self, input: &mut impl BufRead, sha: &str) -> Result<bool, Error> {
        let mut found = self.prefix.as_deref().is_some_and(|p| sha.starts_with(p));
        // %an, %ae and %B are independent fields. Drain all three even
        // after a match so the next row always starts at its object ID.
        for _ in 0..3 {
            self.window.clear();
            record::chunks(input, |mut bytes| {
                while !found && !bytes.is_empty() {
                    let take = bytes.len().min(WINDOW - self.window.len());
                    self.window.extend_from_slice(&bytes[..take]);
                    bytes = &bytes[take..];
                    if self.window.len() == WINDOW {
                        found = self.literal.is_match(&self.window);
                        self.window.copy_within(WINDOW - self.overlap.., 0);
                        self.window.truncate(self.overlap);
                    }
                }
                Ok(())
            })?;
            found = found || self.literal.is_match(&self.window);
        }
        Ok(found)
    }
}
