//! Blocking worker. Neither Git nor the Store runs under the bridge lock.
//! The store's sink only transfers a local value. Serialize it outside all
//! guards, then pin the original grant and both publications for try_send.
use super::*;
use keepdeck_discussions_api::ReviewLink;
use keepdeck_git_operations::{domain::wire::GitFailure, infrastructure::review::changes};
use serde_json::{json, Value};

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
        let (ticket, handle) = self.service.agent(
            self.lease.original.clone(),
            self.lease.current.clone(),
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

    fn run(&self, intent: Intent) -> Result<Value, Failure> {
        if self.cancel.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline {
            return Err(Failure::Denied);
        }
        match intent {
            Intent::Changes => {
                let state = changes(self.mount.checkout()?).map_err(failure)?;
                let rows = state
                    .changes
                    .iter()
                    .enumerate()
                    .map(|(index, c)| {
                        json!({
                            "index":index,"path":c.path,"staged":c.staged,"unstaged":c.unstaged
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"version":state.version,"changes":rows}))
            }
            Intent::Diff(req) => {
                let selection = Selection::Local(req);
                let file = self.file(&selection)?;
                let presentation = file.presentation();
                let Presentation::Git { snapshot } = &presentation else {
                    return Err(Failure::Invalid);
                };
                let key = uuid::Uuid::new_v4().to_string();
                let pair = file.file();
                let value = json!({"file":key,"snapshot":snapshot,"before":pair.before,"after":pair.after,"edits":pair.edits});
                let mut files = self.lease.files.lock().map_err(|_| Failure::Unavailable)?;
                if files.len() == 64 {
                    files.pop_front();
                }
                files.push_back((key, selection, presentation));
                Ok(value)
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
                self.service.execute_notices(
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
                let (_, selection, presentation) = self
                    .lease
                    .files
                    .lock()
                    .map_err(|_| Failure::Unavailable)?
                    .iter()
                    .find(|(k, _, _)| k == &key)
                    .cloned()
                    .ok_or(Failure::Denied)?;
                let file = self.file(&selection)?;
                if file.presentation() != presentation {
                    return Err(Failure::Conflict);
                }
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
            intent,
            deadline,
        } = self;
        if epoch != lease.seat.epoch
            || cancel.cancelled.load(Ordering::Acquire)
            || lease.held(&service, |held| request.admit(held)) != Some(true)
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
        if lease.held(&service, |_| ()).is_none() {
            return false;
        }
        let work = Work {
            service: &service,
            lease: &lease,
            mount,
            cancel,
            deadline,
        };
        use keepdeck_discussions_api::ThreadAction;
        use keepdeck_git_operations::infrastructure::review::Action;
        let assignment = match &intent {
            Intent::Review {
                action:
                    Action::Present {
                        current,
                        assignment_epoch: Some(epoch),
                        ..
                    }
                    | Action::Transition {
                        current,
                        assignment_epoch: Some(epoch),
                        action: ThreadAction::Ready,
                        ..
                    },
                ..
            } => Some((current.review_uid.clone(), epoch.clone())),
            _ => None,
        };
        let answer = work.run(intent);
        let protect = answer.is_ok();
        let bytes = encode(answer);
        if mount.verify().is_err() {
            lease.revoke();
            return false;
        }
        let finish = || {
            lease
                .held(&service, |held| {
                    !cancel.cancelled.load(Ordering::Acquire)
                        && request.finish(held, || send(bytes))
                })
                .unwrap_or(false)
        };
        if let Some((review, epoch)) = assignment.filter(|_| protect) {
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
