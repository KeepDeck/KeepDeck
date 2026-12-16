use super::super::parts::parts_within;
use super::prefix::{compose, read_record};
use crate::record::*;
use crate::{pack, Finished, Palette, Reserve, Setup, VtEmulator};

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

#[test]
fn spill_job_parts_limit_is_rejected_and_cancel_releases_the_cell() {
    let mut emulator = VtEmulator::new(Setup {
        cols: 8,
        rows: 2,
        scrollback: 10_000,
        palette: PALETTE,
        new_line_mode: false,
        cursor_blink: false,
    });
    for number in 0..300 {
        feed(&mut emulator, format!("{number:04}\r\n").as_bytes());
    }
    let job = emulator.take_pack_job().expect("a closed block");
    emulator.install_packed(pack(&job));
    let reserve = Reserve {
        session: 11,
        generation: 12,
        id: 13,
    };
    let job = emulator
        .take_spill_job(reserve, 0)
        .expect("a packed block to spill");
    let raw_len = u32::from_le_bytes(job.bytes()[..4].try_into().expect("raw length word"));

    let prepared = prepare_spill(&job).expect("prepared");
    assert_eq!(prepared.parts().body().as_ptr(), job.bytes().as_ptr());
    let parts = parts_within(
        job.reserve().id,
        job.base(),
        job.geometry(),
        job.bytes(),
        raw_len,
    )
    .expect("at the raw limit");
    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    assert_eq!(
        read_record(&file, parts.descriptor())
            .expect("loaded")
            .as_bytes()
            .len(),
        usize::try_from(raw_len).expect("raw length")
    );
    let lower = raw_len.checked_sub(1).expect("raw length");
    assert!(matches!(
        parts_within(
            job.reserve().id,
            job.base(),
            job.geometry(),
            job.bytes(),
            lower
        ),
        Err(Error::TooLarge)
    ));
    assert_eq!(prepared.parts().body().as_ptr(), job.bytes().as_ptr());
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
}
