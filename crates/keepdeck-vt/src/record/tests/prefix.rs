use crate::lines::{pack_record_body, packed_record_block};
use crate::record::*;
use crate::test_raw::raw;

struct Record {
    raw: Vec<u8>,
    geometry: Vec<u8>,
    packed: Vec<u8>,
    lines: Vec<GeometryLine>,
    descriptor: Descriptor,
    file: Vec<u8>,
}

impl Record {
    fn new(raw: Vec<u8>, packed: Vec<u8>, lines: &[GeometryLine], id: u64, base: u64) -> Self {
        let geometry = write_geometry(lines).expect("geometry");
        let raw_len = u32::try_from(raw.len()).expect("raw length");
        let packed_len = u32::try_from(packed.len()).expect("packed length");
        let descriptor = Descriptor {
            id,
            base,
            lines: u16::try_from(lines.len()).expect("lines"),
            raw_len,
            packed_len,
            record_len: PREFIX_LEN as u64
                + u64::try_from(geometry.len()).expect("geometry length")
                + u64::from(packed_len),
            geom_crc: crc32fast::hash(&geometry),
            body_crc: crc32fast::hash(&packed),
        };
        let prefix = write_prefix(&descriptor).expect("prefix");
        let file = compose(&prefix, &geometry, &packed);
        Self {
            raw,
            geometry,
            packed,
            lines: lines.to_vec(),
            descriptor,
            file,
        }
    }
}

fn compose(prefix: &[u8], geometry: &[u8], packed: &[u8]) -> Vec<u8> {
    let mut file = Vec::with_capacity(prefix.len() + geometry.len() + packed.len());
    file.extend_from_slice(prefix);
    file.extend_from_slice(geometry);
    file.extend_from_slice(packed);
    file
}

fn read_record(file: &[u8], descriptor: &Descriptor) -> Result<Vec<u8>, Error> {
    let prefix = read_prefix(file, descriptor)?;
    let geometry_end = PREFIX_LEN
        .checked_add(usize::from(prefix.geom_len))
        .ok_or(Error::Size)?;
    let geometry = file.get(PREFIX_LEN..geometry_end).ok_or(Error::Truncated)?;
    let packed = file.get(geometry_end..).ok_or(Error::Truncated)?;
    let geometry = read_geometry(geometry, &prefix)?;
    read_body(packed, &geometry)
}

fn replaced_file(descriptor: &Descriptor, geometry: &[u8], packed: &[u8]) -> (Descriptor, Vec<u8>) {
    let replaced = Descriptor {
        geom_crc: crc32fast::hash(geometry),
        body_crc: crc32fast::hash(packed),
        ..*descriptor
    };
    let prefix = write_prefix(&replaced).expect("fresh prefix");
    (replaced, compose(&prefix, geometry, packed))
}

fn arrival_pair() -> [Record; 2] {
    let line = |arrival| GeometryLine {
        cells: 4,
        width: 4,
        continues: false,
        arrival,
    };
    let raw_a = raw(1, 0, &[], &[], &[[4, 0, 0]], b"abcd", b"", b"");
    let raw_b = raw(1, 0, &[], &[], &[[4, 0, 0]], b"wxyz", b"", b"");
    let packed_a = pack_record_body(raw_a.clone());
    let packed_b = pack_record_body(raw_b.clone());
    [
        Record::new(raw_a, packed_a, &[line(1)], 7, 42),
        Record::new(raw_b, packed_b, &[line(2)], 7, 42),
    ]
}

fn two_line_body(first: &[u8], second: &[u8]) -> Vec<u8> {
    let first_end = u32::try_from(first.len()).expect("first line length");
    let second_end = first_end + u32::try_from(second.len()).expect("second line length");
    let mut text = first.to_vec();
    text.extend_from_slice(second);
    raw(
        2,
        0,
        &[],
        &[],
        &[[first_end, 0, 0], [second_end, 0, 0]],
        &text,
        b"",
        b"",
    )
}

fn line_pair() -> [Record; 2] {
    let lines = [
        GeometryLine {
            cells: 2,
            width: 20,
            continues: false,
            arrival: 1,
        },
        GeometryLine {
            cells: 2,
            width: 20,
            continues: false,
            arrival: 1,
        },
    ];
    let raw_a = two_line_body(b"ab", b"cd");
    let raw_b = two_line_body(b"cd", b"ab");
    let packed_a = pack_record_body(raw_a.clone());
    let packed_b = pack_record_body(raw_b.clone());
    [
        Record::new(raw_a, packed_a, &lines, 9, 99),
        Record::new(raw_b, packed_b, &lines, 9, 99),
    ]
}

fn assert_same_record_header(first: &Record, second: &Record) {
    assert_eq!(first.descriptor.id, second.descriptor.id);
    assert_eq!(first.descriptor.base, second.descriptor.base);
    assert_eq!(first.descriptor.lines, second.descriptor.lines);
    assert_eq!(first.descriptor.raw_len, second.descriptor.raw_len);
    assert_eq!(first.descriptor.packed_len, second.descriptor.packed_len);
    assert_eq!(first.descriptor.record_len, second.descriptor.record_len);
    assert_eq!(first.geometry.len(), second.geometry.len());
}

#[test]
fn packed_record_block_round_trips_as_prefixed_v1_file() {
    let (raw, packed, lines) = packed_record_block();
    let record = Record::new(raw.clone(), packed, &lines, 7, 42);
    assert_eq!(
        record.file.len(),
        PREFIX_LEN + record.geometry.len() + record.packed.len()
    );
    assert_eq!(read_record(&record.file, &record.descriptor), Ok(raw));
}

#[test]
fn two_record_pairs_read_with_their_own_descriptors() {
    for pair in [arrival_pair(), line_pair()] {
        assert_same_record_header(&pair[0], &pair[1]);
        for record in &pair {
            assert_eq!(
                read_record(&record.file, &record.descriptor),
                Ok(record.raw.clone())
            );
        }
    }
}

#[test]
fn body_substitution_is_rejected_by_descriptor_body_crc_before_decode() {
    let [first, second] = arrival_pair();
    assert_same_record_header(&first, &second);
    assert_ne!(first.packed, second.packed);
    assert_ne!(first.descriptor.body_crc, second.descriptor.body_crc);

    let (replaced, file) = replaced_file(&first.descriptor, &first.geometry, &second.packed);
    assert!(read_prefix(&file, &replaced).is_ok());
    assert_eq!(
        &file[PREFIX_LEN..PREFIX_LEN + first.geometry.len()],
        first.geometry.as_slice()
    );
    assert_eq!(
        &file[PREFIX_LEN + first.geometry.len()..],
        second.packed.as_slice()
    );
    assert_eq!(file.len(), first.file.len());
    assert_eq!(
        read_prefix(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
    assert_eq!(
        read_record(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
}

#[test]
fn geometry_substitution_is_rejected_at_descriptor_geometry_crc() {
    let [first, second] = arrival_pair();
    assert_same_record_header(&first, &second);
    assert_eq!(first.lines[0].cells(), second.lines[0].cells());
    assert_ne!(first.lines[0].arrival, second.lines[0].arrival);
    assert_eq!(first.lines[0].width, second.lines[0].width);
    assert_ne!(first.geometry, second.geometry);
    assert_ne!(first.descriptor.geom_crc, second.descriptor.geom_crc);

    let (replaced, file) = replaced_file(&first.descriptor, &second.geometry, &first.packed);
    assert!(read_prefix(&file, &replaced).is_ok());
    assert_eq!(
        &file[PREFIX_LEN..PREFIX_LEN + second.geometry.len()],
        second.geometry.as_slice()
    );
    assert_eq!(
        &file[PREFIX_LEN + second.geometry.len()..],
        first.packed.as_slice()
    );
    assert_eq!(file.len(), first.file.len());
    assert_eq!(
        read_prefix(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
    assert_eq!(
        read_record(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
}

#[test]
fn line_order_substitution_with_equal_lengths_fails_crc() {
    let [first, second] = line_pair();
    assert_same_record_header(&first, &second);
    assert_eq!(first.lines[0].cells(), second.lines[0].cells());
    assert_eq!(first.lines[1].cells(), second.lines[1].cells());
    assert_eq!(first.geometry, second.geometry);
    assert_ne!(first.raw, second.raw);
    assert_ne!(first.descriptor.body_crc, second.descriptor.body_crc);

    let (replaced, file) = replaced_file(&first.descriptor, &first.geometry, &second.packed);
    assert!(read_prefix(&file, &replaced).is_ok());
    assert_eq!(
        &file[PREFIX_LEN..PREFIX_LEN + first.geometry.len()],
        first.geometry.as_slice()
    );
    assert_eq!(
        &file[PREFIX_LEN + first.geometry.len()..],
        second.packed.as_slice()
    );
    assert_eq!(file.len(), first.file.len());
    assert_eq!(
        read_prefix(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
    assert_eq!(
        read_record(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
}

#[test]
fn substituted_undecodable_body_is_rejected_before_unpack() {
    let [first, second] = arrival_pair();
    let mut broken = second.packed.clone();
    broken[4..].fill(0xff);
    let (replaced, file) = replaced_file(&first.descriptor, &first.geometry, &broken);
    assert!(read_prefix(&file, &replaced).is_ok());
    assert_eq!(
        read_prefix(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
    assert_eq!(
        read_record(&file, &first.descriptor),
        Err(Error::WrongRecord)
    );
}
