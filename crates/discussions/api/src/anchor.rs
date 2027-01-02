//! An anchor belongs to the original presentation, never the latest reply.
//! A later match is an observation, not an edit of this evidence.
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Anchor {
    /// UTF-16 offsets in the normalized text projection of the selected version.
    ArtifactV1(Excerpt),
    GitV1(Box<GitAnchor>),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excerpt {
    pub start: u32,
    pub end: u32,
    pub prefix: String,
    pub quote: String,
    pub suffix: String,
    /// Absent on earlier rows. A single surviving copy cannot establish
    /// which occurrence was selected in the original presentation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unique_at_capture: Option<bool>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitAnchor {
    /// Full comparison identity, separate from the round's shared snapshot.
    pub comparison: [u8; 32],
    pub source: Comparison,
    pub before: Option<File>,
    pub after: Option<File>,
    pub side: Side,
    /// Zero-based line interval with an exclusive end.
    pub lines: Range<u32>,
    pub excerpt: Excerpt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Before,
    After,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Comparison {
    Staged {
        head: Option<String>,
    },
    Working {
        head: Option<String>,
    },
    Commit {
        parent: Option<String>,
        commit: String,
    },
    Direct {
        left: String,
        right: String,
    },
    MergeBase {
        left: String,
        right: String,
        base: String,
    },
    AgainstWorking {
        left: String,
        untracked: bool,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: Vec<u8>,
    pub mode: Option<u32>,
    pub oid: Option<String>,
    /// Includes the actual WIP bytes when there is no Git object.
    pub content: [u8; 32],
    /// The corresponding hunk on the other side can disappear after commit.
    pub context: Option<Context>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub first_line: u32,
    pub text: String,
}

impl Anchor {
    /// A retry of a pre-upgrade creation can add the new derived proof.
    /// Its original coordinates, text, file and comparison must still match.
    pub fn matches_recorded(&self, recorded: &Self) -> bool {
        if self == recorded {
            return true;
        }
        let excerpt = match recorded {
            Self::GitV1(anchor) => &anchor.excerpt,
            Self::ArtifactV1(excerpt) => excerpt,
        };
        if excerpt.unique_at_capture.is_some() {
            return false;
        }
        let mut legacy = self.clone();
        let selection = match &mut legacy {
            Self::GitV1(anchor) => &mut anchor.excerpt,
            Self::ArtifactV1(excerpt) => excerpt,
        };
        selection.unique_at_capture = None;
        &legacy == recorded
    }

    /// Bound both serialized data and the work of loading a list of drafts.
    pub fn valid(&self) -> bool {
        let Self::GitV1(anchor) = self else {
            return matches!(self, Self::ArtifactV1(q) if q.valid());
        };
        let selected = match anchor.side {
            Side::Before => &anchor.before,
            Side::After => &anchor.after,
        };
        let Some(file) = selected else {
            return false;
        };
        let oid =
            |id: &String| matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit());
        let source = match &anchor.source {
            Comparison::Staged { head } | Comparison::Working { head } => {
                head.as_ref().is_none_or(oid)
            }
            Comparison::Commit { parent, commit } => parent.as_ref().is_none_or(oid) && oid(commit),
            Comparison::Direct { left, right } => oid(left) && oid(right),
            Comparison::MergeBase { left, right, base } => oid(left) && oid(right) && oid(base),
            Comparison::AgainstWorking { left, .. } => oid(left),
        };
        source
            && !anchor.lines.is_empty()
            && anchor.excerpt.valid()
            && anchor.excerpt.fits_lines(anchor.lines.start)
            && file.context.is_none()
            && anchor.excerpt.quote.split_inclusive('\n').count() == anchor.lines.len()
            && [anchor.before.as_ref(), anchor.after.as_ref()]
                .into_iter()
                .flatten()
                .all(|f| {
                    (1..=4096).contains(&f.path.len())
                        && !f.path.contains(&0)
                        && f.oid.as_ref().is_none_or(oid)
                        && f.context.as_ref().is_none_or(|c| {
                            c.text.len() <= QUOTE_LIMIT
                                && c.first_line
                                    .checked_add(c.text.split_inclusive('\n').count() as u32)
                                    .is_some()
                        })
                })
    }
}

impl std::fmt::Debug for Anchor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ArtifactV1(_) => "ArtifactV1",
            Self::GitV1(_) => "GitV1",
        })
    }
}

/// Positions in the caller's text projection. An absent source differs
/// from a present version that no longer contains the original quotation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Location {
    Unique(Range<u32>),
    Ambiguous,
    Missing,
    Unavailable,
}

pub const QUOTE_LIMIT: usize = 16 * 1024;
const CONTEXT_LIMIT: usize = 1024;

impl Excerpt {
    /// Byte ranges must start and end at character boundaries. Preserve
    /// whitespace and line endings exactly as supplied by the source.
    pub fn capture(text: &str, span: Range<usize>, context: Range<usize>) -> Option<Self> {
        if span.is_empty()
            || !text.is_char_boundary(context.start)
            || !text.is_char_boundary(context.end)
        {
            return None;
        }
        let quote = text.get(span.clone())?;
        if quote.len() > QUOTE_LIMIT {
            return None;
        }
        let prefix = text.get(context.start..span.start)?;
        let suffix = text.get(span.end..context.end)?;
        let start = u32::try_from(text[..span.start].encode_utf16().count()).ok()?;
        let end = start.checked_add(quote.encode_utf16().count() as u32)?;
        let mut left = prefix.len().saturating_sub(CONTEXT_LIMIT);
        let mut right = suffix.len().min(CONTEXT_LIMIT);
        while !prefix.is_char_boundary(left) {
            left += 1;
        }
        while !suffix.is_char_boundary(right) {
            right -= 1;
        }
        let block = &text[context.start + left..span.end + right];
        Some(Self {
            unique_at_capture: Some(text.find(block) == text.rfind(block)),
            start,
            end,
            prefix: prefix[left..].into(),
            quote: quote.into(),
            suffix: suffix[..right].into(),
        })
    }

    // The part before a truncated prefix must have room for the rest
    // of the preceding lines, even if each was a single LF.
    fn fits_lines(&self, first: u32) -> bool {
        let units = self.prefix.encode_utf16().count() as u32;
        let breaks = self.prefix.bytes().filter(|b| *b == b'\n').count() as u32;
        (self.prefix.is_empty() || self.prefix.ends_with('\n'))
            && first
                .checked_sub(breaks)
                .is_some_and(|earlier| earlier <= self.start.saturating_sub(units))
            && (self.suffix.is_empty() || self.quote.ends_with('\n'))
    }

    pub fn valid(&self) -> bool {
        !self.quote.is_empty()
            && self.quote.len() <= QUOTE_LIMIT
            && self.prefix.len() <= CONTEXT_LIMIT
            && self.suffix.len() <= CONTEXT_LIMIT
            && self.prefix.encode_utf16().count() <= self.start as usize
            && self
                .end
                .checked_add(self.suffix.encode_utf16().count() as u32)
                .is_some()
            && self.end.checked_sub(self.start) == Some(self.quote.encode_utf16().count() as u32)
    }

    /// The original coordinates are not evidence of uniqueness in a new
    /// version. Search again one character after the first hit for overlaps.
    pub fn locate(&self, text: Option<&str>) -> Location {
        let Some(text) = text else {
            return Location::Unavailable;
        };
        if !self.valid() {
            return Location::Unavailable;
        }
        let block = [self.prefix.as_str(), &self.quote, &self.suffix].concat();
        let Some(first) = text.find(&block) else {
            return Location::Missing;
        };
        let next = first + block.chars().next().unwrap().len_utf8();
        if self.unique_at_capture != Some(true) || text[next..].contains(&block) {
            return Location::Ambiguous;
        }
        let offset = first + self.prefix.len();
        let Ok(start) = u32::try_from(text[..offset].encode_utf16().count()) else {
            return Location::Unavailable;
        };
        let Some(end) = start.checked_add(self.end - self.start) else {
            return Location::Unavailable;
        };
        Location::Unique(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_presentations_keep_the_original_even_if_its_old_position_still_matches() {
        // Projections of the two inert HTML fragments. Inline markup changes,
        // <br> adds a newline, and the final preformatted block loses a space.
        let v1 = "Дубль: Срок & цена.\n🚀 Заказ: Срок & цена.\nСнять: Отмена.\nкод: a  b";
        let v2 =
            "Дубль: Срок & цена.\nВвод\nещё\n🚀 Заказ: Срок & цена.\nДубль: Срок & цена.\nкод: a b";
        let excerpt = |line: usize, quote: &str| {
            let block = v1.lines().nth(line).unwrap();
            let left = v1.find(block).unwrap();
            let start = left + block.find(quote).unwrap();
            Excerpt::capture(v1, start..start + quote.len(), left..left + block.len()).unwrap()
        };
        let ambiguous = excerpt(0, "Срок & цена");
        assert_eq!(ambiguous.locate(Some(v2)), Location::Ambiguous);
        let unique = excerpt(1, "Срок & цена");
        assert_eq!(unique.locate(Some(v2)), Location::Unique(39..50));
        assert_eq!(unique.start..unique.end, 30..41);
        assert_eq!(unique.locate(None), Location::Unavailable);
        assert_eq!(excerpt(2, "Отмена").locate(Some(v2)), Location::Missing);
        assert_eq!(excerpt(3, "a  b").locate(Some(v2)), Location::Missing);
        assert_eq!(
            unique.locate(Some(&v2.replace("Срок &", "Срок\u{a0}&"))),
            Location::Missing
        );
        assert_eq!(unique.quote, "Срок & цена");
    }

    #[test]
    fn one_surviving_artifact_block_cannot_identify_the_selected_duplicate() {
        let v1 = "🚀 Goal.\n🚀 Goal.";
        let quote = Excerpt::capture(v1, 5..9, 0..10).unwrap();
        assert_eq!(quote.locate(Some("🚀 Goal.")), Location::Ambiguous);
        assert_eq!(quote.locate(Some("other")), Location::Missing);
        let overlap = Excerpt::capture("aaaa", 0..3, 0..3).unwrap();
        assert_eq!(overlap.locate(Some("aaa")), Location::Ambiguous);
        let mut legacy = Excerpt::capture("unique", 0..6, 0..6).unwrap();
        legacy.unique_at_capture = None;
        assert_eq!(legacy.locate(Some("unique")), Location::Ambiguous);
    }

    #[test]
    fn stored_context_must_fit_on_both_sides_in_utf16_units() {
        let mut quote = Excerpt::capture("🚀a🚀", 4..5, 0..9).unwrap();
        assert!(quote.valid());
        quote.start = 1;
        quote.end = 2;
        assert!(!quote.valid());
        assert_eq!(quote.locate(Some("🚀a🚀")), Location::Unavailable);
        quote.start = u32::MAX - 2;
        quote.end = u32::MAX - 1;
        assert!(!quote.valid());
    }

    #[test]
    fn considers_overlapping_candidates_and_rejects_split_characters() {
        let excerpt = Excerpt::capture("aaa", 0..3, 0..3).unwrap();
        assert_eq!(excerpt.locate(Some("aaaa")), Location::Ambiguous);
        assert!(Excerpt::capture("🚀", 0..1, 0..4).is_none());
        assert!(Excerpt::capture("a", 1..1, 0..1).is_none());
    }
}
