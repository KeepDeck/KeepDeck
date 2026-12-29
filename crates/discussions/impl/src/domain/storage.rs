use keepdeck_discussions_api::{Operation, Request, StorageLimits};

pub(crate) const DEFAULT_LIMITS: StorageLimits = StorageLimits {
    workspace_mib: 128,
    profile_mib: 512,
};

pub(crate) const MIB: u64 = 1024 * 1024;
pub(crate) const MAX_SERIALIZED: usize = 256 * 1024;
const RESERVE_PERCENT: u64 = 10;

/// Applied only to new writes. A pre-limit receipt must still replay.
pub(crate) fn bounded(request: &Request) -> bool {
    const KEY: usize = 1024;
    match request {
        Request::Create { key, body, .. } | Request::Edit { key, body, .. } => {
            key.len() <= KEY && body.len() <= 64 * 1024
        }
        Request::Publish {
            key,
            selected,
            recipients,
            ..
        } => key.len() <= KEY && selected.len() <= 1024 && recipients.len() <= 256,
        _ => true,
    }
}

/// Totals after applying one positive delta in the tentative transaction.
pub(crate) struct Growth {
    pub workspace: u64,
    pub profile: u64,
    pub limits: StorageLimits,
}

impl Growth {
    pub fn allowed(&self, operation: &Operation) -> bool {
        let percent = if matches!(
            operation,
            Operation::Draft {
                request: Request::Create { .. } | Request::Edit { .. },
                ..
            }
        ) {
            100 - RESERVE_PERCENT
        } else {
            100
        };
        let ceiling = |mib: u32| u64::from(mib) * MIB * percent / 100;
        self.workspace <= ceiling(self.limits.workspace_mib)
            && self.profile <= ceiling(self.limits.profile_mib)
    }
}
