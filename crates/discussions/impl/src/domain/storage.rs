use super::{Effect, Facts};
use keepdeck_discussions_api::{
    Budget, Failure, InputRequest, Operation, Reply, Request, StorageLevel, StorageLimits,
    StorageReport, StorageRequest, WorkspaceUsage,
};

pub(crate) const DEFAULT_LIMITS: StorageLimits = StorageLimits {
    workspace_mib: 128,
    profile_mib: 512,
};

pub(crate) const MIB: u64 = 1024 * 1024;
pub(crate) const MAX_SERIALIZED: usize = 256 * 1024;
pub(crate) const MAX_BODY: usize = 64 * 1024;
pub(crate) const MAX_RECIPIENTS: usize = 256;
const RESERVE_PERCENT: u64 = 10;
const WARNING_PERCENT: u64 = 80;

/// Bound request data before allocation. Legacy publications still replay.
pub fn bounded(request: &Request) -> bool {
    const KEY: usize = 1024;
    const NOTIFICATION_MESSAGE: usize = 4096;
    let message_fits = |message: &Option<String>| {
        message
            .as_ref()
            .is_none_or(|text| text.len() <= NOTIFICATION_MESSAGE)
    };
    match request {
        Request::Create { key, body, .. }
        | Request::Edit { key, body, .. }
        | Request::ReplyDraft { key, body, .. } => key.len() <= KEY && body.len() <= MAX_BODY,
        Request::Transition { key, action, .. } => {
            key.len() <= KEY
                && match action {
                    keepdeck_discussions_api::ThreadAction::Return { explanation } => {
                        explanation.len() <= MAX_BODY
                    }
                    _ => true,
                }
        }
        Request::Present { key, .. } => key.len() <= KEY,
        Request::Publish {
            key,
            selected,
            recipients,
            message,
            ..
        } => {
            key.len() <= KEY
                && selected.len() <= 1024
                && recipients.len() <= MAX_RECIPIENTS
                && message_fits(message)
        }
        Request::Notify {
            key,
            recipients,
            message,
            ..
        } => key.len() <= KEY && recipients.len() <= MAX_RECIPIENTS && message_fits(message),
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
                request: Request::Create { .. }
                    | Request::Edit { .. }
                    | Request::ReplyDraft { .. }
                    | Request::Input(InputRequest::RememberInput { .. }),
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

pub(crate) struct Usage {
    pub version: u32,
    pub limits: StorageLimits,
    pub profile: u64,
    pub workspaces: Vec<(String, u64)>,
    pub database_bytes: u64,
    pub free_pages: u64,
    pub page_bytes: u64,
}

pub(crate) fn valid(request: &StorageRequest) -> bool {
    match request {
        StorageRequest::Read => true,
        StorageRequest::Set { version, limits } => {
            *version > 0 && limits.workspace_mib > 0 && limits.profile_mib > 0
        }
    }
}

fn budget(used: u64, mib: u32) -> Budget {
    let limit = u64::from(mib) * MIB;
    let level = if used >= limit {
        StorageLevel::Full
    } else if used >= limit * (100 - RESERVE_PERCENT) / 100 {
        StorageLevel::Reserved
    } else if used >= (limit * WARNING_PERCENT).div_ceil(100) {
        StorageLevel::Warning
    } else {
        StorageLevel::Normal
    };
    Budget { used, level }
}

pub(super) fn decide(request: &StorageRequest, facts: Facts) -> Effect {
    let Facts::Storage(mut usage) = facts else {
        return Effect::Answer(Err(Failure::Unavailable));
    };
    if let StorageRequest::Set { version, limits } = request {
        if *version != usage.version || usage.version == u32::MAX {
            return Effect::Answer(Err(Failure::Conflict));
        }
        usage.version += 1;
        usage.limits = *limits;
    }
    let report = StorageReport {
        version: usage.version,
        limits: usage.limits,
        warning_percent: WARNING_PERCENT,
        reserve_percent: RESERVE_PERCENT,
        profile: budget(usage.profile, usage.limits.profile_mib),
        workspaces: usage
            .workspaces
            .into_iter()
            .map(|(workspace, used)| WorkspaceUsage {
                workspace,
                budget: budget(used, usage.limits.workspace_mib),
            })
            .collect(),
        database_bytes: usage.database_bytes,
        free_pages: usage.free_pages,
        page_bytes: usage.page_bytes,
    };
    match request {
        StorageRequest::Read => Effect::Answer(Ok(Reply::Storage(report))),
        StorageRequest::Set { .. } => Effect::SetStorage(report),
    }
}
