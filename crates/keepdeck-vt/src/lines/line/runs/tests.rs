use std::collections::BTreeMap;

use super::{check_runs, next_run, Run, Runs, RunsError};
use crate::lines::line::{encode, Sink};
use crate::{Cell, CellFlags, Row, TermColor};

fn number(value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    super::super::super::numbers::put_varint(&mut bytes, value);
    bytes
}

fn triple(gap: u64, len: u64, id: u64) -> Vec<u8> {
    let mut bytes = number(gap);
    bytes.extend(number(len));
    bytes.extend(number(id));
    bytes
}

fn parse(bytes: &[u8], previous_end: u32) -> Result<Option<Run>, RunsError> {
    let mut at = 0;
    let run = next_run(bytes, &mut at, previous_end)?;
    assert_eq!(at, bytes.len());
    Ok(run)
}

#[test]
fn the_shared_triple_parser_distinguishes_end_from_truncation() {
    assert_eq!(parse(b"", 0), Ok(None));
    let bytes = triple(1, 2, 3);
    assert_eq!(
        parse(&bytes, 5),
        Ok(Some(Run {
            start: 6,
            end: 8,
            id: 3,
        }))
    );
    let mut at = bytes.len();
    assert_eq!(next_run(&bytes, &mut at, 8), Ok(None));

    for (truncated, previous_end) in [
        (vec![0x80], 0),
        (vec![0x01], 0),
        (vec![0x01, 0x80], 0),
        (vec![0x01, 0x02], 0),
        (vec![0x01, 0x02, 0x80], 0),
    ] {
        assert_eq!(
            parse(&truncated, previous_end),
            Err(RunsError::Truncated),
            "{truncated:?}"
        );
    }
}

#[test]
fn the_shared_triple_parser_checks_conversion_length_and_sums() {
    for (bytes, previous_end) in [
        (triple(u64::from(u32::MAX) + 1, 1, 0), 0),
        (triple(0, u64::from(u32::MAX) + 1, 0), 0),
        (triple(0, 1, u64::from(u32::MAX) + 1), 0),
        (triple(u64::from(u32::MAX), 1, 0), 1),
        (triple(1, 1, 0), u32::MAX - 1),
    ] {
        assert_eq!(parse(&bytes, previous_end), Err(RunsError::Overflow));
    }
    assert_eq!(parse(&triple(1, 0, 0), 0), Err(RunsError::ZeroLength));
}

#[test]
fn the_checker_accepts_gaps_adjacent_ranges_and_reads_the_whole_stream() {
    let mut runs = triple(0, 2, 0);
    runs.extend(triple(2, 1, 1));
    runs.extend(triple(0, 1, 0));
    assert_eq!(check_runs(&runs, 6, 2), Ok(()));
    assert_eq!(check_runs(&runs, 5, 2), Err(RunsError::PastCells));
    assert_eq!(check_runs(&runs, 6, 1), Err(RunsError::MissingStyle));

    let at_cells = triple(0, 2, 0);
    assert_eq!(check_runs(&at_cells, 2, 1), Ok(()));
    let mut truncated_tail = at_cells.clone();
    truncated_tail.push(0);
    assert_eq!(check_runs(&truncated_tail, 2, 1), Err(RunsError::Truncated));
    let mut extra_run = at_cells.clone();
    extra_run.extend(triple(0, 1, 0));
    assert_eq!(check_runs(&extra_run, 2, 1), Err(RunsError::PastCells));
    assert_eq!(check_runs(&at_cells, 1, 1), Err(RunsError::PastCells));
    assert_eq!(
        check_runs(&triple(0, 0, 0), 1, 1),
        Err(RunsError::ZeroLength)
    );
    assert_eq!(
        check_runs(&triple(0, 1, 0), 1, 0),
        Err(RunsError::MissingStyle)
    );
    assert_eq!(check_runs(b"", 0, 0), Ok(()));
}

#[test]
fn the_encoder_produces_valid_empty_gapped_and_changing_runs() {
    fn encode_runs(rows: &[Row]) -> (u32, Vec<u8>, usize) {
        let mut text = Vec::new();
        let mut runs = Vec::new();
        let mut layout = Vec::new();
        let mut ids = BTreeMap::new();
        let mut styles = 0usize;
        let mut intern = |style: &[u8]| {
            if let Some(&id) = ids.get(style) {
                return id;
            }
            let id = u32::try_from(styles).expect("a style id fits u32");
            ids.insert(style.to_vec(), id);
            styles += 1;
            id
        };
        let header = encode(
            rows,
            Sink {
                text: &mut text,
                runs: &mut runs,
                layout: &mut layout,
            },
            Some(&mut intern),
        );
        (header.shape().cells(), runs, styles)
    }

    let empty = Row::of(vec![Cell::default(); 4], false);
    let (cells, runs, styles) = encode_runs(&[empty]);
    assert!(runs.is_empty());
    assert_eq!(check_runs(&runs, cells, styles), Ok(()));

    let cell = |ch: char, color: TermColor| {
        Cell::new(
            ch,
            color,
            TermColor::Default,
            CellFlags::default(),
            None,
            None,
        )
    };
    let gapped = Row::of(
        vec![
            cell('a', TermColor::Default),
            cell('b', TermColor::Indexed(1)),
            cell('c', TermColor::Indexed(1)),
            cell('d', TermColor::Default),
            cell('e', TermColor::Indexed(2)),
            cell('f', TermColor::Indexed(1)),
        ],
        false,
    );
    let (cells, runs, styles) = encode_runs(&[gapped]);
    assert!(!runs.is_empty());
    assert_eq!(check_runs(&runs, cells, styles), Ok(()));
    let mut trusted = Runs::new(&runs);
    let ids: Vec<Option<u32>> = (0..cells).map(|at| trusted.at(at)).collect();
    assert_eq!(ids[0], None);
    assert!(ids[1].is_some());
    assert_eq!(ids[1], ids[2]);
    assert_eq!(ids[3], None);
    assert!(ids[4].is_some());
    assert_eq!(ids[5], ids[1]);
    assert_ne!(ids[4], ids[1]);

    let changing = Row::of(
        (0..8_u8)
            .map(|at| cell(char::from(b'a' + at), TermColor::Indexed(at % 2)))
            .collect(),
        false,
    );
    let (cells, runs, styles) = encode_runs(&[changing]);
    assert_eq!(check_runs(&runs, cells, styles), Ok(()));
    let mut trusted = Runs::new(&runs);
    let ids: Vec<Option<u32>> = (0..cells).map(|at| trusted.at(at)).collect();
    assert!(ids.iter().all(Option::is_some));
    for pair in ids.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}
