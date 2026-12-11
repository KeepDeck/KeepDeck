//! The process's memory, as the tests that watch it read it.

use std::mem::MaybeUninit;

/// The process's physical footprint, as Activity Monitor's Memory column
/// counts it.
pub fn phys_footprint() -> u64 {
    let mut info = MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: RUSAGE_INFO_V2 writes a rusage_info_v2 into the buffer.
    let status = unsafe {
        libc::proc_pid_rusage(
            libc::getpid(),
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        )
    };
    assert_eq!(status, 0, "proc_pid_rusage");
    // SAFETY: written above.
    unsafe { info.assume_init() }.ri_phys_footprint
}
