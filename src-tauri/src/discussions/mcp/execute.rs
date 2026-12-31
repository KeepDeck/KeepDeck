//! Blocking worker. Neither Git nor the Store runs under the bridge lock.
//! The store's sink only transfers a local value. Serialize it outside all
//! guards, then pin the original grant and both publications for try_send.
use super::*;
use keepdeck_discussions_api::ReviewLink;
use keepdeck_git_operations::{
    domain::{reading::At, wire::GitFailure},
    infrastructure::review::{changes, Pane},
};
use serde_json::{json, Value};
use std::ops::Range;

/// Bytes of one decoded answer to a read of code or of the list of files.
const ANSWER: usize = 16 * 1024;
/// Bytes kept for the keys an answer adds to its head.
const KEYS: usize = 64;
const CHANGES: usize = 100;

/// Where the rest of an answer starts. It names the request and what it read,
/// so a changed checkout is a conflict and never a mix of two versions.
#[derive(Clone)]
pub(super) enum More {
    Changes {
        version: String,
        from: usize,
    },
    Diff {
        file: String,
        at: At,
    },
    Lines {
        file: String,
        side: Pane,
        range: Range<usize>,
        at: At,
    },
}

#[derive(Default)]
pub struct Cancellation {
    cancelled: AtomicBool,
    ticket: Mutex<Option<Revocation>>,
}

impl Cancellation {
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.ticket.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    fn keep(&self, handle: Revocation) -> Result<(), Failure> {
        let mut ticket = self.ticket.lock().map_err(|_| Failure::Denied)?;
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Failure::Denied);
        }
        *ticket = Some(handle);
        Ok(())
    }
}

fn failure(why: GitFailure) -> Failure {
    match why {
        GitFailure::Stale | GitFailure::Changed => Failure::Conflict,
        _ => Failure::Unavailable,
    }
}

impl Mount {
    fn verify(&self) -> Result<(), Failure> {
        self.checkout.verify().map_err(|_| Failure::Denied)?;
        if identify(&self.checkout).map_err(failure)? != self.resource.source {
            return Err(Failure::Denied);
        }
        Ok(())
    }

    fn checkout(&self) -> Result<Checkout, Failure> {
        let checkout = Checkout::open(self.checkout.selected()).map_err(|_| Failure::Denied)?;
        if checkout.selected() != checkout.layout().root
            || identify(&checkout).map_err(failure)? != self.resource.source
        {
            return Err(Failure::Denied);
        }
        Ok(checkout)
    }
}

struct Work<'a> {
    service: &'a Discussions,
    lease: &'a Lease,
    conversation: Option<&'a Arc<str>>,
    mount: &'a Mount,
    cancel: &'a Cancellation,
    deadline: Instant,
}

impl Work<'_> {
    fn ticket(&self, presentation: Presentation, request: Request) -> Result<Ticket, Failure> {
        let target = Target {
            resource: self.mount.resource.clone(),
            presentation,
        };
        let (ticket, handle) = self.service.approve(
            self.lease.caller(self.conversation),
            target,
            request,
            self.deadline,
        )?;
        if ticket.identity != self.lease.identity {
            return Err(Failure::Denied);
        }
        self.cancel.keep(handle)?;
        Ok(ticket)
    }

    fn file(&self, selection: &Selection) -> Result<ReviewFile, Failure> {
        let file = ReviewFile::open(
            self.mount.checkout()?,
            selection.clone(),
            &self.cancel.cancelled,
        )
        .map_err(failure)?;
        if file.source() != &self.mount.resource.source {
            return Err(Failure::Denied);
        }
        Ok(file)
    }

    /// The file behind a key, only while it is still the one that was shown.
    fn reopen(&self, key: &str) -> Result<(ReviewFile, Selection, Presentation), Failure> {
        let (selection, presentation) = self.lease.files.find(key)?;
        let file = self.file(&selection)?;
        if file.presentation() != presentation {
            return Err(Failure::Conflict);
        }
        Ok((file, selection, presentation))
    }

    /// Fill `head` with what fits beside it, and a cursor to the rest.
    fn answer(
        &self,
        mut head: Value,
        fill: impl FnOnce(&mut Value, usize) -> Result<Option<More>, Failure>,
    ) -> Result<Value, Failure> {
        let cursor = uuid::Uuid::new_v4().to_string();
        head["next"] = json!(cursor);
        let room = ANSWER.saturating_sub(head.to_string().len() + KEYS).max(KEYS);
        match fill(&mut head, room)? {
            Some(more) => self.lease.cursors.keep(cursor, more)?,
            None => head["next"] = Value::Null,
        }
        Ok(head)
    }

    fn changes(&self, after: Option<(String, usize)>) -> Result<Value, Failure> {
        let state = changes(self.mount.checkout()?).map_err(failure)?;
        let from = match after {
            Some((version, _)) if version != state.version => return Err(Failure::Conflict),
            Some((_, from)) => from,
            None => 0,
        };
        let head = json!({"version":state.version,"total":state.changes.len()});
        self.answer(head, |head, mut room| {
            let mut rows = Vec::new();
            let mut more = None;
            for (index, c) in state.changes.iter().enumerate().skip(from) {
                let row = json!({
                    "index":index,"path":c.path,"staged":c.staged,"unstaged":c.unstaged
                });
                let size = row.to_string().len() + 1;
                if !rows.is_empty() && (rows.len() == CHANGES || size > room) {
                    more = Some(More::Changes {
                        version: state.version.clone(),
                        from: index,
                    });
                    break;
                }
                room = room.saturating_sub(size);
                rows.push(row);
            }
            head["changes"] = json!(rows);
            Ok(more)
        })
    }

    fn diff(&self, key: String, file: &ReviewFile, at: Option<At>) -> Result<Value, Failure> {
        let Presentation::Git { snapshot } = file.presentation() else {
            return Err(Failure::Invalid);
        };
        let pair = file.file();
        let mut head = json!({"file":key,"snapshot":snapshot});
        if at.is_none() {
            head["before"] = json!(pair.before.as_ref().map(|side| side.facts()));
            head["after"] = json!(pair.after.as_ref().map(|side| side.facts()));
        }
        self.answer(head, |head, room| {
            let (outcome, blocks, next) = pair.blocks(at.unwrap_or_default(), room);
            head["diff"] = json!(outcome);
            head["blocks"] = json!(blocks);
            Ok(next.map(|at| More::Diff { file: key, at }))
        })
    }

    fn lines(
        &self,
        key: String,
        side: Pane,
        range: Range<usize>,
        at: At,
    ) -> Result<Value, Failure> {
        let (file, ..) = self.reopen(&key)?;
        self.answer(json!({"file":key,"side":side}), |head, room| {
            let (part, next) = file
                .file()
                .passage(side, range.clone(), at, room)
                .ok_or(Failure::Invalid)?;
            head["part"] = json!(part);
            Ok(next.map(|at| More::Lines {
                file: key,
                side,
                range,
                at,
            }))
        })
    }

    fn run(&self, intent: Intent) -> Result<Value, Failure> {
        if self.cancel.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline {
            return Err(Failure::Denied);
        }
        match intent {
            Intent::Changes => self.changes(None),
            Intent::Diff(req) => {
                let selection = Selection::Local(req);
                let file = self.file(&selection)?;
                let key = uuid::Uuid::new_v4().to_string();
                self.lease
                    .files
                    .keep(key.clone(), (selection, file.presentation()))?;
                self.diff(key, &file, None)
            }
            Intent::Lines {
                file,
                side,
                first,
                end,
            } => self.lines(file, side, first as usize..end as usize, At::default()),
            Intent::More { cursor } => match self.lease.cursors.find(&cursor)? {
                More::Changes { version, from } => self.changes(Some((version, from))),
                More::Diff { file: key, at } => {
                    let (file, ..) = self.reopen(&key)?;
                    self.diff(key, &file, Some(at))
                }
                More::Lines {
                    file,
                    side,
                    range,
                    at,
                } => self.lines(file, side, range, at),
            },
            Intent::Open {
                review_uid,
                publication_id,
            } => {
                let link = ReviewLink {
                    workspace: self.lease.original.workspace.clone(),
                    review_uid,
                    publication_id,
                };
                let ticket = self.ticket(Presentation::Unavailable, Request::Open { link })?;
                let mut reply = Err(Failure::Unavailable);
                self.service.execute_stored(
                    ticket,
                    self.mount.checkout.clone(),
                    None,
                    |answer| reply = answer,
                )?;
                Ok(json!(
                    bridge::answer(reply?).map_err(|_| Failure::Unavailable)?
                ))
            }
            Intent::Review {
                file: key,
                snapshot,
                action,
            } => {
                let (file, selection, presentation) = self.reopen(&key)?;
                let request = file.request(snapshot.as_deref(), action)?;
                let ticket = self.ticket(presentation, request)?;
                let checkout = self.mount.checkout()?;
                self.mount.verify()?;
                let mut reply = Err(Failure::Unavailable);
                self.service
                    .execute_git(ticket, checkout, selection, |answer| reply = answer)?;
                let reader = Author::Agent {
                    assignment_uuid: self.lease.seat.assignment.clone(),
                };
                Ok(json!(file.answer(reply?, &reader)?))
            }
        }
    }
}

impl Call {
    pub(crate) fn run(
        self,
        epoch: &str,
        cancel: &Cancellation,
        encode: impl FnOnce(Result<Value, Failure>) -> String,
        send: impl FnOnce(String) -> bool,
    ) -> bool {
        let Self {
            service,
            lease,
            mut request,
            conversation,
            intent,
            deadline,
        } = self;
        if epoch != lease.seat.epoch
            || cancel.cancelled.load(Ordering::Acquire)
            || lease.held(&service, conversation.as_ref(), |held| request.admit(held)) != Some(true)
        {
            return false;
        }
        let Some(mount) = lease.open(&service) else {
            return false;
        };
        if mount.verify().is_err() {
            lease.revoke();
            return false;
        }
        if lease
            .held(&service, conversation.as_ref(), |_| ())
            .is_none()
        {
            return false;
        }
        let work = Work {
            service: &service,
            lease: &lease,
            conversation: conversation.as_ref(),
            mount,
            cancel,
            deadline,
        };
        // File lookup and snapshot validation can fail before the store
        // sees a ticket. Such a failure still belongs to the original grant.
        let assignment = match &intent {
            Intent::Review { action, .. } => {
                match keepdeck_discussions::implementer(action.operation()) {
                    Some((review, Some(epoch))) => Some((review.to_owned(), epoch.to_owned())),
                    Some((_, None)) => return false,
                    None => None,
                }
            }
            _ => None,
        };
        let answer = work.run(intent);
        let bytes = encode(answer);
        if mount.verify().is_err() {
            lease.revoke();
            return false;
        }
        let finish = || {
            lease
                .held(&service, conversation.as_ref(), |held| {
                    !cancel.cancelled.load(Ordering::Acquire)
                        && request.finish(held, || send(bytes))
                })
                .unwrap_or(false)
        };
        if let Some((review, epoch)) = assignment {
            return service.with_current_assignment(
                &mount.resource,
                &review,
                &lease.seat.assignment,
                &epoch,
                finish,
            );
        }
        finish()
    }
}
