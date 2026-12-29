//! Recovery points survive receipt rotation. New writes stop at the bound,
//! including incomplete files. No automatic eviction of a user's only copy.
use super::wire::GitFailure;

pub(crate) fn capacity(files: usize, total: u64, local: u64) -> Result<u64, GitFailure> {
    let remaining = (1024_u64 * 1024 * 1024)
        .saturating_sub(total)
        .min((512_u64 * 1024 * 1024).saturating_sub(local));
    if files >= 128 || remaining == 0 {
        Err(GitFailure::ResetStorageFull)
    } else {
        Ok(remaining)
    }
}
