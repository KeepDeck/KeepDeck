//! The page gets only permission names, an opaque reference and a verdict.
//! The authorization URL never crosses the IPC boundary.
use super::{
    accounts::Accounts,
    oauth::{self, Error},
};
use crate::domain::consent::{update, Consent, Decision, Request};
use keepdeck_fsm_runtime::step;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

#[derive(Deserialize, TS)]
#[ts(export, export_to = "mcp/")]
#[serde(rename_all = "camelCase")]
pub struct McpLoginRequest {
    attempt: String,
    project: Option<String>,
    url: String,
    previous: Option<String>,
    saved_name: Option<String>,
    inspect: bool,
    selection: Option<Vec<String>>,
    confirmed: Option<Vec<String>>,
}

#[derive(Serialize, TS)]
#[ts(export, export_to = "mcp/")]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpLoginResult {
    Review {
        available: Vec<String>,
        required: Vec<String>,
        requested: Vec<String>,
    },
    Account {
        id: String,
        granted: Vec<String>,
        extra: Vec<String>,
        expired: bool,
    },
    Expired,
    Browser,
    Cancelled,
    Unavailable,
    Invalid,
    Timeout,
    Registration,
}

impl From<Error> for McpLoginResult {
    fn from(reason: Error) -> Self {
        match reason {
            Error::Expired => Self::Expired,
            Error::Browser => Self::Browser,
            Error::Cancelled => Self::Cancelled,
            Error::Unavailable => Self::Unavailable,
            Error::Invalid => Self::Invalid,
            Error::Timeout => Self::Timeout,
            Error::Registration => Self::Registration,
        }
    }
}

#[derive(Default)]
pub struct Logins(Mutex<BTreeMap<String, (Option<String>, CancellationToken)>>);

impl Logins {
    pub fn cancel(&self, attempt: &str) {
        if let Some((_, token)) = self.0.lock().unwrap().get(attempt) {
            token.cancel();
        }
    }

    pub fn forget(&self, project: &str) {
        for (owner, token) in self.0.lock().unwrap().values() {
            if owner.as_deref() == Some(project) {
                token.cancel();
            }
        }
    }

    pub async fn run(
        &self,
        accounts: &Accounts,
        request: McpLoginRequest,
        open: impl FnOnce(String) -> Result<(), Error> + Send,
    ) -> McpLoginResult {
        let cancel = CancellationToken::new();
        let key = request.attempt.clone();
        {
            let mut active = self.0.lock().unwrap();
            if active.contains_key(&key) {
                return McpLoginResult::Invalid;
            }
            active.insert(key.clone(), (request.project.clone(), cancel.clone()));
        }
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Cancelled),
            result = authorize(accounts, request, open) => result,
        };
        self.0.lock().unwrap().remove(&key);
        result.unwrap_or_else(Into::into)
    }
}

async fn authorize(
    accounts: &Accounts,
    req: McpLoginRequest,
    open: impl FnOnce(String) -> Result<(), Error> + Send,
) -> Result<McpLoginResult, Error> {
    let project = req.project.as_deref();
    let original = accounts.original(project, req.saved_name.as_deref())?;
    let (granted, extra) = match req
        .previous
        .as_deref()
        .map(|id| accounts.status(project, &req.url, id))
    {
        Some(McpLoginResult::Account { granted, extra, .. }) => (granted, extra),
        _ => (vec![], vec![]),
    };
    let mut state = Consent::Waiting;
    let request = Request {
        discovery: oauth::discover(&req.url).await?,
        granted,
        extra,
        selection: req.selection,
        confirmed: req.confirmed,
        inspect: req.inspect,
    };
    if let Some(decision) = step(&mut state, request, update).pop() {
        return match decision {
            Decision::Review {
                available,
                required,
                requested,
            } => Ok(McpLoginResult::Review {
                available,
                required,
                requested,
            }),
            Decision::Reject(reason) => Err(reason),
        };
    }
    let Consent::Accepted(scopes) = state else {
        return Err(Error::Invalid);
    };
    let credentials = oauth::login(&req.url, scopes, open).await?;
    let granted = credentials.scopes();
    let id = accounts.stage_from(project, req.url, req.previous, credentials, original)?;
    let owner = accounts.clone();
    let pending = id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(1800)).await;
        owner.discard(&pending);
    });
    Ok(McpLoginResult::Account {
        id,
        granted,
        extra: vec![],
        expired: false,
    })
}
