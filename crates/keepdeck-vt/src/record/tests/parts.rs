use super::super::parts::parts_within;
use super::prefix::{compose, read_record};
use crate::lines::packed_record_block;
use crate::record::*;

#[test]
fn real_block_parts_borrow_body_and_round_trip() {
    let (raw, packed, lines) = packed_record_block();
    let before = packed.clone();
    let parts = record_parts(7, 42, &lines, &packed).expect("parts");

    assert_eq!(parts.body().as_ptr(), packed.as_ptr());
    assert_eq!(parts.body(), packed.as_slice());
    let geometry = write_geometry(&lines).expect("geometry");
    assert_eq!(parts.geometry(), geometry.as_slice());
    let prefix = write_prefix(parts.descriptor()).expect("prefix");
    assert_eq!(parts.prefix(), &prefix);
    assert_eq!(parts.descriptor().id, 7);
    assert_eq!(parts.descriptor().base, 42);
    assert_eq!(
        parts.descriptor().lines,
        u16::try_from(lines.len()).expect("lines")
    );
    let raw_len = u32::from_le_bytes(packed[..4].try_into().expect("raw length word"));
    assert_eq!(parts.descriptor().raw_len, raw_len);
    assert_eq!(
        parts.descriptor().packed_len,
        u32::try_from(packed.len()).expect("packed length")
    );
    assert_eq!(parts.descriptor().geom_crc, crc32fast::hash(&geometry));
    assert_eq!(parts.descriptor().body_crc, crc32fast::hash(&packed));

    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    assert_eq!(
        parts.descriptor().record_len,
        u64::try_from(file.len()).expect("file length")
    );
    let loaded = read_record(&file, parts.descriptor()).expect("loaded");
    assert_eq!(loaded.as_bytes(), raw.as_slice());
    assert_eq!(packed, before);
}

#[test]
fn packed_shorter_than_size_word_is_size() {
    let (_, packed, lines) = packed_record_block();
    for len in 0..usize::try_from(LZ4_SIZE_LEN).expect("size word length") {
        assert!(
            matches!(
                record_parts(7, 42, &lines, &packed[..len]),
                Err(Error::Size)
            ),
            "length {len}"
        );
    }
}

#[test]
fn declared_raw_len_above_limit_is_too_large() {
    let (_, packed, lines) = packed_record_block();
    let mut too_big = packed.clone();
    too_big[..4].copy_from_slice(&(MAX_RAW_LEN + 1).to_le_bytes());
    let before = too_big.clone();
    assert!(matches!(
        record_parts(7, 42, &lines, &too_big),
        Err(Error::TooLarge)
    ));
    assert_eq!(too_big, before);
}

#[test]
fn invalid_geometry_is_returned_and_input_is_unchanged() {
    let (_, packed, mut lines) = packed_record_block();
    lines[0].width = 0;
    let before = packed.clone();
    assert!(matches!(
        record_parts(7, 42, &lines, &packed),
        Err(Error::Geometry(0))
    ));
    assert_eq!(packed, before);
}

pub(crate) fn check_parts_limit<'a>(
    id: u64,
    base: u64,
    lines: &[GeometryLine],
    packed: &'a [u8],
    raw_len: u32,
) -> Parts<'a> {
    let before = packed.to_vec();
    let parts = parts_within(id, base, lines, packed, raw_len).expect("at limit");
    assert_eq!(parts.body().as_ptr(), packed.as_ptr());
    let lower = raw_len.checked_sub(1).expect("real raw length");
    assert!(matches!(
        parts_within(id, base, lines, packed, lower),
        Err(Error::TooLarge)
    ));
    assert_eq!(packed, before.as_slice());
    parts
}

#[test]
fn parts_within_uses_its_limit_and_leaves_input_unchanged() {
    let (raw, packed, lines) = packed_record_block();
    let raw_len = u32::from_le_bytes(packed[..4].try_into().expect("raw length word"));
    let parts = check_parts_limit(7, 42, &lines, &packed, raw_len);
    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    assert_eq!(
        read_record(&file, parts.descriptor())
            .expect("loaded")
            .as_bytes(),
        raw.as_slice()
    );
}

#[test]
fn a_spill_s_sizes_reserve_the_prefix_geometry_job_lines_and_packed_body() {
    let (_, packed, lines) = packed_record_block();
    let count = u64::try_from(lines.len()).expect("lines");
    let line = u64::try_from(std::mem::size_of::<GeometryLine>()).expect("line size");
    let packed_len = u64::try_from(packed.len()).expect("packed length");
    let expected = 48 + 12 * count + line * count + packed_len;
    let sizes = spill_sizes(42, &lines, &packed).expect("sizes");
    assert_eq!(sizes.write_reservation(), Ok(expected), "the take's estimate");
    let parts = record_parts(7, 42, &lines, &packed).expect("parts");
    assert_eq!(
        write_reservation(parts.descriptor()),
        Ok(expected),
        "the prepared record's"
    );
}

#[test]
fn a_spill_s_sizes_refuse_as_its_parts_do() {
    let (_, packed, lines) = packed_record_block();
    let last = u64::MAX - u64::try_from(lines.len()).expect("lines");
    let mut too_big = packed.clone();
    too_big[..4].copy_from_slice(&(MAX_RAW_LEN + 1).to_le_bytes());
    let mut wrong = lines.clone();
    wrong[0].width = 0;
    type Case<'a> = (&'a str, u64, &'a [GeometryLine], &'a [u8], Error);
    let cases: [Case<'_>; 5] = [
        ("no length word", 42, &lines, &packed[..3], Error::Size),
        ("a raw length past the limit", 42, &lines, &too_big, Error::TooLarge),
        ("a line of no width", 42, &wrong, &packed, Error::Geometry(0)),
        ("no line", 42, &[], &packed, Error::Size),
        ("numbers past the last", last + 1, &lines, &packed, Error::Range),
    ];
    for (case, base, lines, packed, error) in cases {
        assert_eq!(
            record_parts(7, base, lines, packed).err(),
            Some(error),
            "{case}: the parts"
        );
        assert_eq!(
            spill_sizes(base, lines, packed).err(),
            Some(error),
            "{case}: the sizes"
        );
    }
    // The last numbers there are still a record.
    assert!(record_parts(7, last, &lines, &packed).is_ok());
    assert!(spill_sizes(last, &lines, &packed).is_ok());
}
