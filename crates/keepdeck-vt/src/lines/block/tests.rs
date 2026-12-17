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
    let ones = expected.iter().all(|&value| value == 1);
    let small = expected.iter().all(|&value| (1..=256).contains(&value));
    let bytes = match &index.arrival {
        super::recorded::Arrival::Ones => {
            assert!(ones, "all-ones arrivals are stored as Ones");
            0
        }
        super::recorded::Arrival::Small(arrivals) => {
            assert!(
                small && !ones,
                "mixed arrivals up to 256 are stored as Small"
            );
            assert_eq!(arrivals.len(), expected.len());
            for (at, (&stored, &value)) in arrivals.iter().zip(expected).enumerate() {
                assert_eq!(u32::from(stored) + 1, value, "stored arrival at index {at}");
            }
            std::mem::size_of_val(&**arrivals)
        }
        super::recorded::Arrival::Words(arrivals) => {
            assert!(!small, "arrivals outside 1..=256 are stored as Words");
            assert_eq!(arrivals.as_ref(), expected);
            std::mem::size_of_val(&**arrivals)
        }
    };
    let expected_bytes = if ones {
        0
    } else if small {
        expected.len()
    } else {
        std::mem::size_of_val(expected)
    };
    assert_eq!(bytes, expected_bytes, "arrival payload bytes");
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
            match &mut index.arrival {
                super::recorded::Arrival::Ones => {
                    panic!("the block stores an arrival array");
                }
                super::recorded::Arrival::Small(arrivals) => {
                    let mut shortened = std::mem::take(arrivals).into_vec();
                    assert!(shortened.len() > 1, "the arrivals stay non-empty");
                    shortened.pop();
                    *arrivals = shortened.into_boxed_slice();
                }
                super::recorded::Arrival::Words(arrivals) => {
                    let mut shortened = std::mem::take(arrivals).into_vec();
                    assert!(shortened.len() > 1, "the arrivals stay non-empty");
                    shortened.pop();
                    *arrivals = shortened.into_boxed_slice();
                }
            }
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
