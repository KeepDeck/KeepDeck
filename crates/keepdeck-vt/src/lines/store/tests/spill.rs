use std::ops::ControlFlow;

use super::{row_of, store_of};
use crate::lines::block::Body;
use crate::lines::pack::{pack, unpack};
use crate::lines::LineStore;
use crate::record::{prepare_spill, read_body, read_geometry, read_prefix, PREFIX_LEN};
use crate::{Finished, LineNo, Palette, Reserve, RowId, Setup, Toward, VtEmulator};

const PALETTE: Palette = Palette {
    foreground: [0; 3],
    background: [0; 3],
    cursor: [0; 3],
    ansi: [[0; 3]; 16],
};

fn feed(emulator: &mut VtEmulator, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let taken = emulator.process(bytes).unwrap_or(bytes.len());
        bytes = &bytes[taken..];
    }
}

fn emulator_with(lines: usize) -> VtEmulator {
    let mut emulator = VtEmulator::new(Setup {
        cols: 8,
        rows: 2,
        scrollback: 10_000,
        palette: PALETTE,
        new_line_mode: false,
        cursor_blink: false,
    });
    for number in 0..lines {
        feed(&mut emulator, format!("{number:04}\r\n").as_bytes());
    }
    emulator
}

fn pack_all(emulator: &mut VtEmulator) {
    while let Some(job) = emulator.take_pack_job() {
        emulator.install_packed(pack(&job));
    }
}

fn pack_store(store: &mut LineStore) {
    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
}

fn history(emulator: &mut VtEmulator) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    emulator.scan(LineNo(0), Toward::Newer, |line, text| {
        lines.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    lines
}

fn stored_rows(emulator: &VtEmulator) -> usize {
    let view = emulator.view();
    view.held() - view.visible_rows()
}

fn compose(prefix: &[u8], geometry: &[u8], packed: &[u8]) -> Vec<u8> {
    let mut file = Vec::with_capacity(prefix.len() + geometry.len() + packed.len());
    file.extend_from_slice(prefix);
    file.extend_from_slice(geometry);
    file.extend_from_slice(packed);
    file
}

#[test]
fn vt_emulator_spills_and_cancels_the_oldest_block() {
    let mut emulator = emulator_with(1300);
    assert!(stored_rows(&emulator) >= 768, "enough store lines");
    pack_all(&mut emulator);
    let before = history(&mut emulator);
    let reserve = Reserve {
        session: 1,
        generation: 2,
        id: 3,
    };
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("the oldest block is eligible");
    assert_eq!(job.reserve(), reserve);
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    let attempt = job.attempt;

    let prepared = prepare_spill(&job).expect("prepared");
    let parts = prepared.parts();
    assert_eq!(parts.body().as_ptr(), job.bytes().as_ptr());
    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    let prefix = read_prefix(&file, parts.descriptor()).expect("prefix");
    let geometry_end = PREFIX_LEN + usize::from(prefix.geom_len);
    let geometry = read_geometry(&file[PREFIX_LEN..geometry_end], &prefix).expect("geometry");
    let loaded = read_body(&file[geometry_end..], &geometry).expect("loaded");
    assert_eq!(geometry.lines(), job.geometry());
    assert_eq!(loaded.id(), reserve.id);
    assert_eq!(loaded.base(), job.base());
    assert_eq!(loaded.as_bytes(), unpack(job.bytes()).as_ref());
    drop(prepared);
    assert_eq!(history(&mut emulator), before);

    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
    assert_eq!(history(&mut emulator), before);
    let retry = emulator
        .take_spill_job(
            Reserve {
                session: 1,
                generation: 2,
                id: 4,
            },
            512,
        )
        .expect("the same block is issued again");
    assert_eq!(retry.base(), 0);
    assert!(retry.attempt > attempt, "a fresh attempt");
    assert_eq!(emulator.cancel_spill(retry), Finished::Cancelled);
    assert_eq!(history(&mut emulator), before);
}

#[test]
fn vt_emulator_closes_boundaries_and_keeps_one_spill_in_flight() {
    let mut emulator = emulator_with(1300);
    pack_all(&mut emulator);
    let held = history(&mut emulator).len();
    let reserve = Reserve {
        session: 5,
        generation: 6,
        id: 7,
    };
    assert!(emulator.take_spill_job(reserve, held).is_none());
    assert!(emulator.take_spill_job(reserve, usize::MAX).is_none());
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("an eligible block");
    assert!(emulator.take_spill_job(reserve, 512).is_none());
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn vt_emulator_spill_selection_ignores_shown_windows() {
    let mut emulator = emulator_with(1300);
    pack_all(&mut emulator);
    emulator.show(
        1,
        8,
        RowId {
            line: LineNo(0),
            sub: 0,
        },
        3,
    );
    let job = emulator
        .take_spill_job(
            Reserve {
                session: 7,
                generation: 8,
                id: 9,
            },
            512,
        )
        .expect("a shown block is still eligible");
    assert_eq!(job.base(), 0);
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn vt_emulator_spills_main_history_under_the_alt_screen() {
    let mut emulator = emulator_with(1300);
    pack_all(&mut emulator);
    let before = history(&mut emulator);
    feed(&mut emulator, b"\x1b[?1049h");
    let reserve = Reserve {
        session: 8,
        generation: 9,
        id: 10,
    };
    let job = emulator
        .take_spill_job(reserve, 512)
        .expect("main history is still available");
    assert_eq!(job.base(), 0);
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
    feed(&mut emulator, b"\x1b[?1049l");
    assert_eq!(history(&mut emulator), before);
}

#[test]
fn vt_emulator_does_not_spill_while_lines_are_pending() {
    let mut emulator = emulator_with(1300);
    pack_all(&mut emulator);
    feed(&mut emulator, b"\x1b[3J");
    let reserve = Reserve {
        session: 10,
        generation: 11,
        id: 12,
    };
    assert!(emulator.take_spill_job(reserve, 0).is_none());
}

#[test]
fn foreign_emulator_cancel_is_stale_and_keeps_the_cell() {
    let mut first = emulator_with(1300);
    let mut second = emulator_with(1300);
    pack_all(&mut first);
    pack_all(&mut second);
    let first_reserve = Reserve {
        session: 20,
        generation: 1,
        id: 30,
    };
    let second_reserve = Reserve {
        session: 20,
        generation: 2,
        id: 30,
    };
    let first_job = first.take_spill_job(first_reserve, 512).expect("first job");
    let second_job = second
        .take_spill_job(second_reserve, 512)
        .expect("second job");
    assert_eq!(first_job.made, second_job.made);
    assert_eq!(first_job.attempt, second_job.attempt);
    assert_eq!(first.cancel_spill(second_job), Finished::Stale);
    assert!(first.take_spill_job(first_reserve, 512).is_none());
    assert_eq!(first.cancel_spill(first_job), Finished::Cancelled);
}

#[test]
fn store_spill_job_borrows_the_packed_body_and_attempt_grows() {
    let mut store = store_of(800);
    pack_store(&mut store);
    let reserve = Reserve {
        session: 40,
        generation: 41,
        id: 42,
    };
    assert!(store.take_spill_job(reserve, store.lines()).is_none());
    let job = store
        .take_spill_job(reserve, 512)
        .expect("the oldest block");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    let Body::Packed(body) = &store.blocks[0].body else {
        panic!("the oldest block is packed");
    };
    assert_eq!(job.bytes().as_ptr(), body.bytes.as_ptr());
    let first_attempt = job.attempt;
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    let retry = store
        .take_spill_job(
            Reserve {
                session: 40,
                generation: 41,
                id: 43,
            },
            512,
        )
        .expect("the same block again");
    assert_eq!(retry.base(), 0);
    assert!(retry.attempt > first_attempt);
    assert_eq!(store.cancel_spill(retry), Finished::Cancelled);
}

#[test]
fn spill_boundary_counts_gaps_between_held_line_numbers() {
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..256 {
        store.push(&[row_of(number)], number, None);
    }
    for number in 300..556 {
        store.push(&[row_of(number)], number, None);
    }
    assert_eq!(store.blocks.len(), 2);
    pack_store(&mut store);
    let reserve = Reserve {
        session: 50,
        generation: 51,
        id: 52,
    };
    assert!(store.take_spill_job(reserve, 257).is_none());
    let job = store
        .take_spill_job(reserve, 256)
        .expect("the fully older block");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn spill_boundary_counts_trimmed_front_and_end_lines() {
    let mut store = store_of(800);
    pack_store(&mut store);
    store.set_limit(795);
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks[0].front, 5);
    let job = store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 62,
            },
            512,
        )
        .expect("front-trimmed block is eligible");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);

    let mut store = store_of(512);
    pack_store(&mut store);
    let pulled = store.pull().expect("newest line is taken back");
    assert_eq!(pulled.number, 511);
    assert_eq!(store.blocks[1].end, 255);
    assert!(store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 63,
            },
            256
        )
        .is_none());
    let job = store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 64,
            },
            255,
        )
        .expect("block fully before the boundary");
    assert_eq!(job.base(), 0);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);

    let kept_end: u64 = store.blocks[1].headers[..255]
        .iter()
        .map(|header| u64::from(header.arrival))
        .sum();
    store.set_limit(usize::try_from(kept_end).expect("kept arrival"));
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks.len(), 1);
    assert_eq!(store.blocks[0].base, 256);
    assert_eq!(store.blocks[0].front, 0);
    assert_eq!(store.blocks[0].end, 255);
    let job = store
        .take_spill_job(
            Reserve {
                session: 60,
                generation: 61,
                id: 65,
            },
            0,
        )
        .expect("end-trimmed block still spills its full geometry");
    assert_eq!(job.base(), 256);
    assert_eq!(job.geometry().len(), 256);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
}

#[test]
fn spill_attempt_does_not_wrap_after_maximum() {
    let mut store = store_of(800);
    pack_store(&mut store);
    store.attempt = u64::MAX - 1;
    let reserve = Reserve {
        session: 70,
        generation: 71,
        id: 72,
    };
    let job = store
        .take_spill_job(reserve, 512)
        .expect("one last attempt");
    assert_eq!(job.attempt, u64::MAX);
    assert_eq!(store.cancel_spill(job), Finished::Cancelled);
    assert!(store.take_spill_job(reserve, 512).is_none());
    assert_eq!(store.attempt, u64::MAX);
    assert!(store.spill.is_none());
}
