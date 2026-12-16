use super::{put_varint, read_u32, read_varint, NumberError};

#[test]
fn varint_round_trips_at_the_value_boundaries() {
    for (value, expected) in [
        (0_u64, &[0x00][..]),
        (127, &[0x7f][..]),
        (128, &[0x80, 0x01][..]),
        (u64::from(u32::MAX), &[0xff, 0xff, 0xff, 0xff, 0x0f][..]),
        (u64::from(u32::MAX) + 1, &[0x80, 0x80, 0x80, 0x80, 0x10][..]),
        (
            u64::MAX,
            &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01][..],
        ),
    ] {
        let mut bytes = Vec::new();
        put_varint(&mut bytes, value);
        assert_eq!(bytes, expected, "encoding {value}");
        let mut at = 0;
        assert_eq!(read_varint(&bytes, &mut at), Ok(value), "reading {value}");
        assert_eq!(at, bytes.len());
    }
}

#[test]
fn varint_reads_a_sequence_and_stops_at_each_end() {
    let values = [0, 127, 128, 16_384, u64::from(u32::MAX) + 1, u64::MAX];
    let mut bytes = Vec::new();
    for &value in &values {
        put_varint(&mut bytes, value);
    }
    let mut at = 0;
    let mut read = Vec::new();
    while at < bytes.len() {
        read.push(read_varint(&bytes, &mut at).expect("a whole number"));
    }
    assert_eq!(read, values);
    assert_eq!(at, bytes.len());
    assert_eq!(read_varint(&bytes, &mut at), Err(NumberError::Truncated));
}

#[test]
fn varint_rejects_truncation_outside_starts_and_overflow() {
    assert_eq!(read_varint(&[], &mut 0), Err(NumberError::Truncated));
    assert_eq!(read_varint(&[0x80], &mut 0), Err(NumberError::Truncated));
    assert_eq!(
        read_varint(&[0x80, 0x80], &mut 0),
        Err(NumberError::Truncated)
    );
    assert_eq!(read_varint(&[0x00], &mut 1), Err(NumberError::Truncated));
    let mut outside = usize::MAX;
    assert_eq!(
        read_varint(&[0x00], &mut outside),
        Err(NumberError::Truncated)
    );

    for byte in [0x02, 0x80, 0x81, 0x7f, 0xff] {
        let mut bytes = [0xff; 10];
        bytes[9] = byte;
        assert_eq!(
            read_varint(&bytes, &mut 0),
            Err(NumberError::Overflow),
            "tenth byte {byte:#x}"
        );
    }
    let mut at = 0;
    assert_eq!(read_varint(&[0x80, 0x00], &mut at), Ok(0));
    assert_eq!(at, 2);
}

#[test]
fn u32_le_reads_edges_and_rejects_partial_slices() {
    for value in [0, 127, 128, u32::MAX] {
        assert_eq!(read_u32(&value.to_le_bytes(), 0), Ok(value));
    }
    let bytes = [0xff, 0xff, 0xff, 0xff, 0x78, 0x56, 0x34, 0x12];
    assert_eq!(read_u32(&bytes[4..], 0), Ok(0x1234_5678));
    assert_eq!(read_u32(&bytes, 4), Ok(0x1234_5678));
    for len in 0..4 {
        assert_eq!(read_u32(&bytes[..len], 0), Err(NumberError::Truncated));
    }
    assert_eq!(read_u32(&bytes[4..7], 0), Err(NumberError::Truncated));
    assert_eq!(read_u32(&bytes, 5), Err(NumberError::Truncated));
    assert_eq!(read_u32(&bytes, usize::MAX), Err(NumberError::Overflow));
}
