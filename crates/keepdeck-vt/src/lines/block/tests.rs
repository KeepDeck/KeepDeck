use std::sync::Arc;

use super::super::line::LineHeader;
use super::super::pack::{Packed, Source};
use super::{Block, Body, Recorded};

pub(in crate::lines) fn recorded_of(block: &Block) -> Option<Recorded> {
    block.record
}

pub(in crate::lines) fn plain_headers(block: &Block) -> Option<&[LineHeader]> {
    if block.has_record() {
        None
    } else {
        Some(&block.headers)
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
    match &block.body {
        Body::Packed(packed) => Some(packed),
        _ => None,
    }
}
