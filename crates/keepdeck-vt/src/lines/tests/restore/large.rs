use super::super::super::block::BlockView;
use super::super::super::line::{layout, LineHeader, LinePrefix};
use super::super::{feed, report_record, PALETTE};
use super::{assert_restored, recorded, rows_diff};
use crate::record::MAX_RAW_LEN;
use crate::{Row, Setup, VtEmulator};

const MAX_LINK_CHARS: usize = 9_999_999;
const MAX_LINK_BYTES: usize = 29_999_997;

fn streamed(width: usize, rows: usize, write: impl FnOnce(&mut VtEmulator)) -> Vec<Row> {
    let mut emulator = VtEmulator::new(Setup {
        cols: width,
        rows,
        scrollback: 0,
        palette: PALETTE,
        new_line_mode: false,
        cursor_blink: false,
    });
    write(&mut emulator);
    let view = emulator.view();
    (0..=view.cursor().row)
        .map(|row| view.row(view.visible_start() + row).into_owned())
        .collect()
}

fn open_max_link(emulator: &mut VtEmulator, distinct: bool) {
    feed(emulator, b"\x1b]8;;");
    let block = "\u{0800}".repeat(4096).into_bytes();
    let common = MAX_LINK_CHARS - 1;
    for _ in 0..common / 4096 {
        feed(emulator, &block);
    }
    feed(emulator, &block[..(common % 4096) * 3]);
    if distinct {
        feed(emulator, "\u{0801}".as_bytes());
    } else {
        feed(emulator, "\u{0800}".as_bytes());
    }
    feed(emulator, b"\x1b\\");
}

fn restored_line(body: &[u8], index: usize, header: &LineHeader) -> (Vec<Row>, Vec<u32>) {
    let view = BlockView::of(body);
    let mut rows = Vec::new();
    let mut starts = Vec::new();
    layout(
        view.line(index),
        LinePrefix::all(header.shape()),
        view.palette(),
        usize::from(header.width),
        0,
        &mut rows,
        &mut starts,
    );
    (rows, starts)
}

fn as_lines(rows: &[Row]) -> Vec<&[Row]> {
    rows.iter().map(std::slice::from_ref).collect()
}

fn assert_heavy_lines(original: &[Row], body: &[u8], headers: &[LineHeader]) -> Vec<Row> {
    assert_eq!(original.len(), headers.len());
    let mut first = Vec::new();
    for (index, header) in headers.iter().enumerate() {
        let (restored, starts) = restored_line(body, index, header);
        assert!(
            rows_diff(&original[index..=index], &restored).is_none(),
            "line {index}"
        );
        assert_eq!(starts, [0], "line {index}");
        if index == 0 {
            first = restored;
        }
    }
    first
}

fn report(name: &str, record: &super::Recorded) {
    report_record(
        name,
        record.headers.len(),
        record.raw_len,
        record.packed_len,
        record.geometry_len,
        record.record_len,
    );
}

#[test]
fn large_single_wrapped_line_restores() {
    let input = vec![b'a'; 76_800];
    let rows = streamed(300, 258, |emulator| feed(emulator, &input));
    assert_eq!(rows.len(), 256);
    let record = recorded(&[rows.as_slice()], 7, 42);
    assert_eq!(record.headers.len(), 1);
    assert_eq!(record.raw_len, 76_836);
    assert_eq!(record.geometry_len, 12);
    let view = BlockView::of(record.loaded.as_bytes());
    assert_eq!(view.line(0).text.len(), 76_800);
    assert_restored(&rows, record.loaded.as_bytes(), 0, &record.headers[0]);
    report("wrapped line", &record);
}

#[test]
fn large_dense_styles_and_empty_lines_restore() {
    let mut source = String::with_capacity(4000 * 48 + 510);
    for index in 0..4000_u32 {
        let r = (index >> 8) as u8;
        let g = ((index >> 4) & 0xf) as u8;
        let b = (index & 0xf) as u8;
        source.push_str(&format!("\x1b[38;2;{r};{g};{b};48;2;1;2;3;58;2;4;5;6;4ma"));
    }
    for _ in 0..255 {
        source.push_str("\r\n");
    }
    let rows = streamed(4000, 258, |emulator| feed(emulator, source.as_bytes()));
    assert_eq!(rows.len(), 256);
    let lines = as_lines(&rows);
    let record = recorded(&lines, 8, 43);
    assert_eq!(record.headers.len(), 256);
    assert_eq!(record.raw_len, 102_968);
    assert_eq!(record.geometry_len, 256 * 12);
    let view = BlockView::of(record.loaded.as_bytes());
    assert_eq!(view.palette().offsets.len() / 4, 4000);
    assert_eq!(view.palette().bytes.len(), 4000 * 16);
    assert_eq!(view.line(0).text.len(), 4000);
    for (index, header) in record.headers.iter().enumerate() {
        assert_restored(
            &rows[index..=index],
            record.loaded.as_bytes(),
            index,
            header,
        );
    }
    report("dense styles", &record);
}

#[test]
#[ignore]
fn heavy_maximal_link_restores() {
    let rows = streamed(2, 258, |emulator| {
        open_max_link(emulator, false);
        feed(emulator, b"x");
        feed(emulator, b"\x1b]8;;\x1b\\");
        for _ in 0..255 {
            feed(emulator, b"\r\n");
        }
    });
    assert_eq!(rows.len(), 256);
    let lines = as_lines(&rows);
    let record = recorded(&lines, 9, 44);
    assert_eq!(record.headers.len(), 256);
    assert_eq!(record.raw_len, 30_003_110);
    assert_eq!(record.geometry_len, 256 * 12);
    let view = BlockView::of(record.loaded.as_bytes());
    assert_eq!(view.palette().offsets.len() / 4, 1);
    assert_eq!(view.palette().bytes.len(), 30_000_006);
    assert_eq!(view.line(0).text, "x");
    let restored = assert_heavy_lines(&rows, record.loaded.as_bytes(), &record.headers);
    let original_link = rows[0].cells()[0].hyperlink().expect("link");
    let restored_link = restored[0].cells()[0].hyperlink().expect("restored link");
    assert_eq!(original_link.len(), MAX_LINK_BYTES);
    assert_eq!(restored_link.len(), MAX_LINK_BYTES);
    assert!(restored_link == original_link, "restored link differs");
    assert_eq!(original_link.as_bytes().last(), Some(&0x80));
    report("maximal link", &record);
}

#[test]
#[ignore]
fn heavy_two_maximal_link_styles_restore() {
    let rows = streamed(2, 258, |emulator| {
        open_max_link(emulator, false);
        feed(emulator, b"a");
        open_max_link(emulator, true);
        feed(emulator, b"b");
        feed(emulator, b"\x1b]8;;\x1b\\");
        for _ in 0..255 {
            feed(emulator, b"\r\n");
        }
    });
    assert_eq!(rows.len(), 256);
    let lines = as_lines(&rows);
    let record = recorded(&lines, 10, 45);
    assert_eq!(record.headers.len(), 256);
    assert_eq!(record.geometry_len, 256 * 12);
    assert!(record.raw_len <= usize::try_from(MAX_RAW_LEN).expect("raw limit"));
    let view = BlockView::of(record.loaded.as_bytes());
    assert_eq!(view.palette().offsets.len() / 4, 2);
    assert_eq!(view.palette().bytes.len(), 2 * 30_000_006);
    assert_eq!(view.line(0).text, "ab");
    let restored = assert_heavy_lines(&rows, record.loaded.as_bytes(), &record.headers);
    let original_a = rows[0].cells()[0].hyperlink().expect("first link");
    let original_b = rows[0].cells()[1].hyperlink().expect("second link");
    let restored_a = restored[0].cells()[0]
        .hyperlink()
        .expect("restored first link");
    let restored_b = restored[0].cells()[1]
        .hyperlink()
        .expect("restored second link");
    assert_eq!(original_a.len(), MAX_LINK_BYTES);
    assert_eq!(original_b.len(), MAX_LINK_BYTES);
    assert_eq!(restored_a.len(), MAX_LINK_BYTES);
    assert_eq!(restored_b.len(), MAX_LINK_BYTES);
    assert!(original_a != original_b, "the two links must differ");
    assert!(restored_a == original_a, "first restored link differs");
    assert!(restored_b == original_b, "second restored link differs");
    assert_eq!(original_a.as_bytes().last(), Some(&0x80));
    assert_eq!(original_b.as_bytes().last(), Some(&0x81));
    report("two maximal link styles", &record);
}
