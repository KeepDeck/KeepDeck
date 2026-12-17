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

pub(in crate::lines) fn held_lines_ptr(block: &Block) -> Option<*const u8> {
    match &block.content {
        super::Content::Recorded { held, .. } => Some(held.lines.as_ptr().cast::<u8>()),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn recorded_index_ptr(block: &Block) -> Option<*const u8> {
    match &block.content {
        super::Content::Recorded { index, .. } => {
            let ptr: *const super::recorded::Index = &**index;
            Some(ptr.cast::<u8>())
        }
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn assert_recorded_arrival(block: &Block, expected: &[u32]) {
    let super::Content::Recorded { index, held } = &block.content else {
        panic!("the block has a record");
    };
    assert_eq!(block.len(), expected.len());
    assert_eq!(index.hashes.len(), expected.len());
    assert_eq!(held.lines.len(), expected.len());
    if expected.iter().all(|&value| value == 1) {
        assert!(
            matches!(&index.arrival, super::recorded::Arrival::Ones),
            "all-ones arrivals are stored as Ones"
        );
    } else {
        let super::recorded::Arrival::Each(arrivals) = &index.arrival else {
            panic!("mixed arrivals are stored as Each");
        };
        assert_eq!(arrivals.as_ref(), expected);
    }
    for (index, &value) in expected.iter().enumerate() {
        assert_eq!(block.arrival(index), value, "arrival at index {index}");
    }
}

pub(in crate::lines) enum Corruption {
    ShortenHashes,
    ShortenArrivals,
    ShortenHeldLines,
    EnlargeDescriptorLines,
    ExtendEnd,
    MarkRefused,
}

pub(in crate::lines) fn corrupt(block: &mut Block, corruption: Corruption) {
    match corruption {
        Corruption::ShortenHashes => {
            let super::Content::Recorded { index, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let mut hashes = std::mem::take(&mut index.hashes).into_vec();
            assert!(hashes.len() > 1, "the hashes stay non-empty");
            hashes.pop();
            index.hashes = hashes.into_boxed_slice();
        }
        Corruption::ShortenArrivals => {
            let super::Content::Recorded { index, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let super::recorded::Arrival::Each(arrivals) = &mut index.arrival else {
                panic!("the block stores Each arrivals");
            };
            let mut shortened = std::mem::take(arrivals).into_vec();
            assert!(shortened.len() > 1, "the arrivals stay non-empty");
            shortened.pop();
            *arrivals = shortened.into_boxed_slice();
        }
        Corruption::ShortenHeldLines => {
            let super::Content::Recorded { held, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let mut lines = std::mem::take(&mut held.lines).into_vec();
            assert!(lines.len() > 1, "the held lines stay non-empty");
            lines.pop();
            held.lines = lines.into_boxed_slice();
        }
        Corruption::EnlargeDescriptorLines => {
            let super::Content::Recorded { index, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let lines = usize::from(index.recorded.descriptor.lines);
            assert_eq!(lines, index.hashes.len(), "the fixture starts valid");
            assert!(lines > 0, "the hashes are non-empty");
            index.recorded.descriptor.lines =
                u16::try_from(lines + 1).expect("the enlarged line count fits");
        }
        Corruption::ExtendEnd => {
            assert_eq!(block.end, block.len(), "the fixture starts valid");
            block.end = block.len() + 1;
        }
        Corruption::MarkRefused => {
            block.refused = true;
        }
    }
}
