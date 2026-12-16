use super::prefix::{compose, read_record};
use crate::lines::numbered_emulator;
use crate::record::{check_parts_limit, prepare_spill, Loaded, PreparedSpill};
use crate::{pack, Finished, Reserve};

/// Checks a prepared spill through the same composed prefix/geometry/body
/// path, returning what the record decoder accepted.
pub(crate) fn check_prepared_spill(prepared: &PreparedSpill<'_>) -> Loaded {
    let parts = prepared.parts();
    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    let loaded = read_record(&file, parts.descriptor()).expect("prepared spill record");
    assert_eq!(loaded.id(), parts.descriptor().id);
    assert_eq!(loaded.base(), parts.descriptor().base);
    assert_eq!(
        loaded.as_bytes().len(),
        usize::try_from(parts.descriptor().raw_len).expect("raw length")
    );
    loaded
}

#[test]
fn spill_job_parts_limit_is_rejected_and_cancel_releases_the_cell() {
    let mut emulator = numbered_emulator(300);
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
    let parts = check_parts_limit(
        job.reserve().id,
        job.base(),
        job.geometry(),
        job.bytes(),
        raw_len,
    );
    assert_eq!(parts.body().as_ptr(), job.bytes().as_ptr());
    assert_eq!(parts.descriptor(), prepared.parts().descriptor());
    let loaded = check_prepared_spill(&prepared);
    assert_eq!(loaded.id(), reserve.id);
    assert_eq!(loaded.base(), job.base());
    drop(prepared);
    assert_eq!(emulator.cancel_spill(job), Finished::Cancelled);
}
