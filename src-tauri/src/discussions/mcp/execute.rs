//! Blocking worker. Neither Git nor the Store runs under the bridge lock.
//! The store's sink only transfers a local value. Serialize it outside all
//! guards, then pin the original grant and both publications for try_send.
use super::*;
use keepdeck_discussions_api::ReviewLink;
use keepdeck_git_operations::{
    domain::{
        reading::{At, Name, Reading},
        wire::{GitFailure, GitName},
    },
    infrastructure::review::{changes, Pane},
};
use serde_json::{json, Value};
use std::ops::Range;

/// Bytes of one decoded answer to a read of code or of the list of files.
const ANSWER: usize = 16 * 1024;
/// Bytes kept for the keys an answer adds to its head.
const KEYS: usize = 64;
const CHANGES: usize = 100;

/// Bytes of the comparisons and of the lists that a session keeps, so that
/// reading on does not read the checkout again. One file always fits.
pub(super) const READINGS: usize = 4 * 1024 * 1024;
pub(super) const LISTS: usize = 1024 * 1024;

/// Where the rest of an answer starts. It names what the first part was read
/// from. That stays as it was, or is read again and must be the same version,
/// so the parts never mix two.
#[derive(Clone)]
pub(super) enum More {
    Changes {
        list: String,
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
        range: Range<u32>,
        at: At,
    },
}

struct Change {
    path: GitName,
    staged: char,
    unstaged: char,
}

/// The changed files of one version, or as many of them as may be kept.
pub(super) struct List {
    version: String,
    total: usize,
    from: usize,
    rows: Vec<Change>,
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
        let (selection, presentation) = self.lease.files.find(key)?.ok_or(Failure::Denied)?;
        let file = self.file(&selection)?;
        if file.presentation() != presentation {
            return Err(Failure::Conflict);
        }
        Ok((file, selection, presentation))
    }

    /// What the agent was shown under a key. It owes nothing to the files of
    /// today: a write checks them by itself, in `reopen`.
    fn reading(&self, key: &str) -> Result<(Presentation, Arc<Reading>), Failure> {
        let known = self.lease.files.find(key)?.ok_or(Failure::Denied)?;
        if let Some(reading) = self.lease.readings.find(key)? {
            return Ok((known.1, reading));
        }
        let (file, _, presentation) = self.reopen(key)?;
        Ok((presentation, self.hold(key, file)?))
    }

    fn hold(&self, key: &str, file: ReviewFile) -> Result<Arc<Reading>, Failure> {
        let reading = Arc::new(Reading::new(file.into_comparison()));
        self.lease
            .readings
            .keep(key.to_owned(), reading.size(), reading.clone())?;
        Ok(reading)
    }

    /// Fill `head` with what fits beside it, and a cursor to the rest.
    fn answer(
        &self,
        mut head: Value,
        fill: impl FnOnce(&mut Value, usize) -> Result<Option<More>, Failure>,
    ) -> Result<Value, Failure> {
        let cursor = uuid::Uuid::new_v4().to_string();
        head["next"] = json!(cursor);
        let room = ANSWER
            .saturating_sub(head.to_string().len() + KEYS)
            .max(KEYS);
        match fill(&mut head, room)? {
            Some(more) => self.lease.cursors.keep(cursor, 0, more)?,
            None => head["next"] = Value::Null,
        }
        Ok(head)
    }

    /// Observe the changed files, and keep those from `from` on.
    fn list(&self, key: &str, version: Option<&str>, from: usize) -> Result<Arc<List>, Failure> {
        let state = changes(self.mount.checkout()?).map_err(failure)?;
        if version.is_some_and(|version| version != state.version) {
            return Err(Failure::Conflict);
        }
        let mut size = 0;
        let mut rows = Vec::new();
        for c in state.changes.iter().skip(from) {
            let path = match &c.path {
                GitName::Text(text) => text.len(),
                GitName::Raw { bytes } => bytes.len(),
            };
            size += size_of::<Change>() + path;
            if !rows.is_empty() && size > LISTS {
                break;
            }
            rows.push(Change {
                path: c.path.clone(),
                staged: c.staged,
                unstaged: c.unstaged,
            });
        }
        rows.shrink_to_fit();
        let list = Arc::new(List {
            total: state.changes.len(),
            version: state.version,
            from,
            rows,
        });
        self.lease
            .lists
            .keep(key.to_owned(), size.min(LISTS), list.clone())?;
        Ok(list)
    }

    fn changes(&self, key: String, list: &List, from: usize) -> Result<Value, Failure> {
        let head = json!({"version":list.version,"total":list.total});
        self.answer(head, |head, mut room| {
            let mut rows = Vec::new();
            for (index, c) in (from..).zip(&list.rows[from - list.from..]) {
                let mut row = json!(Name::from(&c.path));
                row["index"] = json!(index);
                row["staged"] = json!(c.staged);
                row["unstaged"] = json!(c.unstaged);
                let size = row.to_string().len() + 1;
                if !rows.is_empty() && (rows.len() == CHANGES || size > room) {
                    break;
                }
                room = room.saturating_sub(size);
                rows.push(row);
            }
            let end = from + rows.len();
            head["changes"] = json!(rows);
            Ok((end < list.total).then(|| More::Changes {
                list: key,
                version: list.version.clone(),
                from: end,
            }))
        })
    }

    fn diff(
        &self,
        key: String,
        presentation: Presentation,
        reading: &Reading,
        at: Option<At>,
    ) -> Result<Value, Failure> {
        let Presentation::Git { snapshot } = presentation else {
            return Err(Failure::Invalid);
        };
        let mut head = json!({"file":key,"snapshot":snapshot});
        if at.is_none() {
            head["before"] = json!(reading.before());
            head["after"] = json!(reading.after());
        }
        self.answer(head, |head, room| {
            let (outcome, blocks, next) = reading.blocks(at, room);
            head["diff"] = json!(outcome);
            head["blocks"] = json!(blocks);
            Ok(next.map(|at| More::Diff { file: key, at }))
        })
    }

    fn lines(
        &self,
        key: String,
        side: Pane,
        range: Range<u32>,
        at: Option<At>,
    ) -> Result<Value, Failure> {
        let (_, reading) = self.reading(&key)?;
        self.answer(json!({"file":key,"side":side}), |head, room| {
            let (part, next) = reading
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
            Intent::Changes => {
                let key = uuid::Uuid::new_v4().to_string();
                let list = self.list(&key, None, 0)?;
                self.changes(key, &list, 0)
            }
            Intent::Diff(req) => {
                let selection = Selection::Local(req);
                let file = self.file(&selection)?;
                let presentation = file.presentation();
                let key = uuid::Uuid::new_v4().to_string();
                self.lease
                    .files
                    .keep(key.clone(), 0, (selection, presentation.clone()))?;
                let reading = self.hold(&key, file)?;
                self.diff(key, presentation, &reading, None)
            }
            Intent::Lines {
                file,
                side,
                first,
                end,
            } => self.lines(file, side, first..end, None),
            Intent::More { cursor } => {
                match self.lease.cursors.find(&cursor)?.ok_or(Failure::Denied)? {
                    More::Changes {
                        list: key,
                        version,
                        from,
                    } => {
                        let kept = self.lease.lists.find(&key)?.filter(|list| {
                            (list.from..list.from + list.rows.len()).contains(&from)
                        });
                        let list = match kept {
                            Some(list) => list,
                            None => self.list(&key, Some(&version), from)?,
                        };
                        self.changes(key, &list, from)
                    }
                    More::Diff { file: key, at } => {
                        let (presentation, reading) = self.reading(&key)?;
                        self.diff(key, presentation, &reading, Some(at))
                    }
                    More::Lines {
                        file,
                        side,
                        range,
                        at,
                    } => self.lines(file, side, range, Some(at)),
                }
            }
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
