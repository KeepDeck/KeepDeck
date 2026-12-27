use super::super::super::numbers::put_varint;
use super::{Exception, ExceptionError, Exceptions, CLUSTER, EMPTY_RUN, GAP, UNIT};

fn number(value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_varint(&mut bytes, value);
    bytes
}

fn record(delta: u64, kind: u8, value: u64, style: Option<u64>) -> Vec<u8> {
    let mut bytes = number(delta);
    bytes.push(kind);
    bytes.extend(number(value));
    if let Some(style) = style {
        bytes.extend(number(style));
    }
    bytes
}

fn next(bytes: &[u8]) -> Result<Option<Exception>, ExceptionError> {
    let mut exceptions = Exceptions::new(bytes);
    exceptions.try_next()
}

fn valid_gap() -> (Vec<u8>, Exception) {
    (
        record(300, GAP, 70_000, Some(300)),
        Exception {
            at: 300,
            kind: GAP,
            value: 70_000,
            style: 300,
        },
    )
}

#[test]
fn empty_stream_all_kinds_multibyte_numbers_and_exact_end() {
    assert_eq!(next(b""), Ok(None));
    for (kind, style) in [
        (EMPTY_RUN, None),
        (CLUSTER, None),
        (UNIT, None),
        (GAP, Some(300)),
    ] {
        let bytes = record(300, kind, 70_000, style);
        let expected = Exception {
            at: 300,
            kind,
            value: 70_000,
            style: u32::try_from(style.unwrap_or(0)).expect("style fits u32"),
        };
        let mut exceptions = Exceptions::new(&bytes);
        assert_eq!(exceptions.try_next(), Ok(Some(expected)));
        assert_eq!(exceptions.try_next(), Ok(None));
        assert_eq!(exceptions.try_next(), Ok(None));
    }

    let max = record(
        u64::from(u32::MAX),
        GAP,
        u64::from(u32::MAX),
        Some(u64::from(u32::MAX)),
    );
    assert_eq!(
        next(&max),
        Ok(Some(Exception {
            at: u32::MAX,
            kind: GAP,
            value: u32::MAX,
            style: u32::MAX,
        }))
    );
}

#[test]
fn same_position_entries_and_increase_after_them() {
    let mut bytes = Vec::new();
    for (delta, kind, value, style) in [
        (5, EMPTY_RUN, 2, None),
        (0, CLUSTER, 3, None),
        (0, UNIT, 4, None),
        (0, GAP, 2, Some(9)),
        (3, CLUSTER, 1, None),
        (128, UNIT, 130, None),
    ] {
        bytes.extend(record(delta, kind, value, style));
    }
    let expected = [
        Exception {
            at: 5,
            kind: EMPTY_RUN,
            value: 2,
            style: 0,
        },
        Exception {
            at: 5,
            kind: CLUSTER,
            value: 3,
            style: 0,
        },
        Exception {
            at: 5,
            kind: UNIT,
            value: 4,
            style: 0,
        },
        Exception {
            at: 5,
            kind: GAP,
            value: 2,
            style: 9,
        },
        Exception {
            at: 8,
            kind: CLUSTER,
            value: 1,
            style: 0,
        },
        Exception {
            at: 136,
            kind: UNIT,
            value: 130,
            style: 0,
        },
    ];
    let mut exceptions = Exceptions::new(&bytes);
    let mut got = Vec::new();
    loop {
        match exceptions.try_next() {
            Ok(Some(exception)) => got.push(exception),
            Ok(None) => break,
            Err(error) => panic!("valid sample failed: {error:?}"),
        }
    }
    assert_eq!(got, expected);
    assert_eq!(exceptions.try_next(), Ok(None));
    assert_eq!(Exceptions::new(&bytes).collect::<Vec<_>>(), expected);
}

#[test]
fn truncation_before_tag_inside_numbers_and_missing_style() {
    let (valid, expected) = valid_gap();
    assert_eq!(next(&valid), Ok(Some(expected)));
    assert_eq!(next(&valid[..0]), Ok(None));
    for len in 1..valid.len() {
        assert_eq!(
            next(&valid[..len]),
            Err(ExceptionError::Truncated),
            "cut at {len}"
        );
    }
    let delta_only = number(300);
    assert_eq!(next(&delta_only), Err(ExceptionError::Truncated));
    let missing_style = record(300, GAP, 70_000, None);
    assert_eq!(next(&missing_style), Err(ExceptionError::Truncated));
}

#[test]
fn unknown_tag_is_rejected_from_a_valid_entry() {
    let (valid, expected) = valid_gap();
    assert_eq!(next(&valid), Ok(Some(expected)));
    let tag_at = number(300).len();
    for tag in [4, 5, 0xff] {
        let mut bad = valid.clone();
        bad[tag_at] = tag;
        assert_eq!(next(&bad), Err(ExceptionError::UnknownKind));
    }
}

#[test]
fn each_number_narrowing_is_rejected() {
    assert_eq!(
        next(&record(300, GAP, 70_000, Some(300))),
        Ok(Some(valid_gap().1))
    );
    let over = u64::from(u32::MAX) + 1;
    for (bytes, field) in [
        (record(over, EMPTY_RUN, 1, None), "delta"),
        (record(1, EMPTY_RUN, over, None), "value"),
        (record(1, GAP, 2, Some(over)), "style"),
    ] {
        assert_eq!(
            next(&bytes),
            Err(ExceptionError::Narrowing),
            "field {field}"
        );
    }
    let mut malformed = vec![0xff; 9];
    malformed.push(0x02);
    assert_eq!(next(&malformed), Err(ExceptionError::Overflow));
}

#[test]
fn delta_plus_previous_position_overflow_is_an_error() {
    let first = record(u64::from(u32::MAX), EMPTY_RUN, 1, None);
    let mut bytes = first;
    bytes.extend(record(1, CLUSTER, 1, None));
    let mut exceptions = Exceptions::new(&bytes);
    assert_eq!(
        exceptions.try_next(),
        Ok(Some(Exception {
            at: u32::MAX,
            kind: EMPTY_RUN,
            value: 1,
            style: 0,
        }))
    );
    assert_eq!(exceptions.try_next(), Err(ExceptionError::Overflow));
}

#[test]
fn invalid_tail_after_a_complete_entry_is_rejected() {
    let (valid, expected) = valid_gap();
    assert_eq!(next(&valid), Ok(Some(expected)));
    for (tail, error) in [
        (&b"\xff"[..], ExceptionError::Truncated),
        (&b"\x00"[..], ExceptionError::Truncated),
        (&[0, 4][..], ExceptionError::UnknownKind),
        (&[0, EMPTY_RUN][..], ExceptionError::Truncated),
    ] {
        let mut bytes = valid.clone();
        bytes.extend_from_slice(tail);
        let mut exceptions = Exceptions::new(&bytes);
        assert_eq!(exceptions.try_next(), Ok(Some(expected)));
        assert_eq!(exceptions.try_next(), Err(error), "tail {tail:?}");
    }
}
