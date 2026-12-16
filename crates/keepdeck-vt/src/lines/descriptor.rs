//! The immutable metadata of one stored record.

/// One record's verified descriptor: its identity, bounds and section CRCs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub id: u64,
    pub base: u64,
    pub lines: u16,
    pub raw_len: u32,
    pub packed_len: u32,
    pub record_len: u64,
    pub geom_crc: u32,
    pub body_crc: u32,
}
