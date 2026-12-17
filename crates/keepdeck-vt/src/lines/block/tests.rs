use std::sync::Arc;

use super::super::line::LineHeader;
use super::super::pack::{Packed, Source};
use super::{Block, Body, Recorded};

pub(in crate::lines) fn recorded_of(block: &Block) -> Option<Recorded> {
    match &block.content {
        super::Content::Recorded { index, .. } => Some(index.recorded),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn plain_headers(block: &Block) -> Option<&[LineHeader]> {
    match &block.content {
        super::Content::Plain { headers, .. } => Some(headers),
        super::Content::Recorded { .. } => None,
    }
}

pub(in crate::lines) fn packed_bytes(block: &Block) -> Option<&[u8]> {
    match block.source() {
        Source::Packed(bytes) => Some(bytes),
        _ => None,
    }
}

pub(in crate::lines) fn closed_bytes(block: &Block) -> Option<&[u8]> {
    match block.source() {
        Source::Closed(bytes) => Some(bytes),
        _ => None,
    }
}

pub(in crate::lines) fn packed_owner(block: &Block) -> Option<&Arc<Packed>> {
    match &block.content {
        super::Content::Plain { body, .. } => match body {
            Body::Packed(packed) => Some(packed),
            _ => None,
        },
        super::Content::Recorded { held, .. } => Some(&held.packed),
    }
}
