use crate::domain::{update, Authority, Effect, Event, State, Subject};
use keepdeck_discussions_api::{Failure, Operation, Reply, Request};
use keepdeck_fsm_runtime::step;
use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;
use uuid::Uuid;

mod input;
mod notices;
mod rows;
mod storage;

pub struct Store<A> {
    db: Mutex<Connection>,
    /// Taken only while `db` is held.
    counts: Mutex<rows::Counts>,
    authority: A,
    profile: String,
}

struct Held<'a, A: Authority + 'a> {
    db: MutexGuard<'a, Connection>,
    subject: Subject,
    guard: A::Guard<'a>,
}

fn uuid() -> String {
    Uuid::new_v4().to_string()
}

fn valid_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| {
        id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
            && id.to_string() == value
    })
}

fn unavailable<T>(_: T) -> Failure {
    Failure::Unavailable
}

fn count(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let n: i64 = row.get(index)?;
    u64::try_from(n).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, n))
}

impl<A: Authority> Store<A> {
    /// Open under exclusive ownership of the KeepDeck home. The profile is
    /// minted only with the first schema, never to repair missing identity.
    pub fn open(path: &Path, authority: A) -> Result<Self, Failure> {
        let mut db = Connection::open(path).map_err(unavailable)?;
        db.pragma_update(None, "foreign_keys", true)
            .map_err(unavailable)?;
        // A second writer must not make us wait while holding the grant.
        db.busy_timeout(Duration::ZERO).map_err(unavailable)?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(unavailable)?;
        let version = tx
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .map_err(unavailable)?;
        match version {
            0 => {
                tx.execute_batch(include_str!("schema.sql"))
                    .map_err(unavailable)?;
                tx.execute("INSERT INTO profile VALUES (1, ?1)", [uuid()])
                    .map_err(unavailable)?;
            }
            1..=22 => {}
            _ => return Err(Failure::Unavailable),
        }
        if version < 2 {
            tx.execute_batch(include_str!("anchors.sql"))
                .map_err(unavailable)?;
        }
        if version < 3 {
            tx.execute_batch(include_str!("publications.sql"))
                .map_err(unavailable)?;
        }
        if version < 4 {
            tx.execute_batch(include_str!("notices.sql"))
                .map_err(unavailable)?;
        }
        if version < 6 {
            tx.execute_batch(include_str!("rounds.sql"))
                .map_err(unavailable)?;
        }
        if version < 7 {
            tx.execute_batch(include_str!("decisions.sql"))
                .map_err(unavailable)?;
        }
        if version < 8 {
            tx.execute_batch(include_str!("history.sql"))
                .map_err(unavailable)?;
        }
        if version < 9 {
            tx.execute_batch(include_str!("assignments.sql"))
                .map_err(unavailable)?;
        }
        if version < 10 {
            tx.execute_batch(include_str!("thread_tasks.sql"))
                .map_err(unavailable)?;
        }
        if version < 11 {
            tx.execute_batch(include_str!("drafts.sql"))
                .map_err(unavailable)?;
        }
        if version < 12 {
            rows::index_drafts(&tx).map_err(unavailable)?;
        }
        if version < 13 {
            tx.execute_batch("ALTER TABLE rounds ADD COLUMN provenance TEXT;")
                .map_err(unavailable)?;
        }
        if version < 14 {
            tx.execute_batch(include_str!("inputs.sql"))
                .map_err(unavailable)?;
        }
        if version < 15 {
            tx.execute_batch(include_str!("discarded.sql"))
                .map_err(unavailable)?;
        }
        if version < 16 {
            tx.execute_batch(include_str!("reply_numbers.sql"))
                .map_err(unavailable)?;
        }
        if version < 17 {
            tx.execute_batch(include_str!("notice_batches.sql"))
                .map_err(unavailable)?;
        }
        if version < 18 {
            tx.execute_batch(include_str!("resolved.sql"))
                .map_err(unavailable)?;
        }
        if version < 19 {
            tx.execute_batch(include_str!("pairs.sql"))
                .map_err(unavailable)?;
        }
        if version < 20 {
            tx.execute_batch(include_str!("deleted.sql"))
                .map_err(unavailable)?;
        }
        if version < 21 {
            // Older notices are about a round or a publication, never a thread.
            tx.execute_batch("ALTER TABLE notice_batches ADD COLUMN thread TEXT;")
                .map_err(unavailable)?;
        }
        // Every step above names the workspace, as it was written.
        if version < 22 {
            tx.execute_batch(include_str!("projects.sql"))
                .map_err(unavailable)?;
        }
        // The quota tables came with schema 5. A store from before it gets
        // them below, under today's names.
        if (5..22).contains(&version) {
            tx.execute_batch(
                "ALTER TABLE workspace_usage RENAME TO project_usage;
                 ALTER TABLE project_usage RENAME COLUMN workspace TO project;
                 ALTER TABLE storage_policy RENAME COLUMN workspace_mib TO project_mib;",
            )
            .map_err(unavailable)?;
        }
        // Fills what schema 19 added. It runs today's statements, so it comes
        // after the names.
        if version < 19 {
            rows::index_pairs(&tx).map_err(unavailable)?;
        }
        input::install(&tx).map_err(unavailable)?;
        storage::install(&tx, version < 5).map_err(unavailable)?;
        if version < 22 {
            tx.pragma_update(None, "user_version", 22)
                .map_err(unavailable)?;
        }
        let profile: String = tx
            .query_row("SELECT uuid FROM profile WHERE singleton = 1", [], |row| {
                row.get(0)
            })
            .map_err(unavailable)?;
        if !valid_uuid(&profile) {
            return Err(Failure::Unavailable);
        }
        tx.commit().map_err(unavailable)?;
        Ok(Self {
            db: Mutex::new(db),
            counts: Mutex::default(),
            authority,
            profile,
        })
    }

    /// Recheck an agent response encoded outside execute. Keep the assignment
    /// stable through the nonblocking send, which pins the original session.
    pub fn with_current_assignment(
        &self,
        resource: &keepdeck_discussions_api::Resource,
        review_uid: &str,
        assignment_uuid: &str,
        epoch: &str,
        send: impl FnOnce() -> bool,
    ) -> bool {
        let subject = Subject::Agent {
            assignment_uuid: assignment_uuid.into(),
        };
        self.db.lock().is_ok_and(|db| {
            rows::assignment(&db, resource, review_uid)
                .is_ok_and(|assignment| subject.may_use(assignment.as_ref(), Some(epoch)))
                && send()
        })
    }

    fn check_assignment(
        &self,
        db: &Connection,
        grant: &A::Grant,
        operation: &Operation,
        subject: &Subject,
        guard: &A::Guard<'_>,
    ) -> Result<(), Failure> {
        let Operation::Draft { target, request } = operation else {
            return Ok(());
        };
        if let Some((review, epoch)) = crate::domain::implementer(request) {
            if !self.authority.can_present(grant, guard, target, review)
                || !subject.may_use(
                    rows::assignment(db, &target.resource, review)?.as_ref(),
                    epoch,
                )
            {
                return Err(Failure::Denied);
            }
        }
        Ok(())
    }

    // The source owner may reopen a large comparison. Never wait for the
    // connection with its live grant held: commit and send take the opposite
    // order. If another transaction won, discard the check and start it anew.
    fn acquire<'a>(
        &'a self,
        grant: &'a A::Grant,
        operation: &Operation,
    ) -> Result<Held<'a, A>, Failure> {
        loop {
            let (subject, guard) = self
                .authority
                .lock(grant, operation)
                .ok_or(Failure::Denied)?;
            match self.db.try_lock() {
                Ok(db) => {
                    self.check_assignment(&db, grant, operation, &subject, &guard)?;
                    return Ok(Held { db, subject, guard });
                }
                Err(TryLockError::Poisoned(_)) => return Err(Failure::Unavailable),
                Err(TryLockError::WouldBlock) => {
                    drop(guard);
                    drop(self.db.lock().map_err(unavailable)?);
                }
            }
        }
    }

    /// Synchronous on the database worker. Deliver directly to the trusted
    /// response sink under the guard. The sink must neither block nor reenter
    /// the authority. A lost grant suppresses even errors revealing existence.
    pub fn execute(
        &self,
        grant: &A::Grant,
        operation: &Operation,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        let lock = |db: &Connection| {
            let (subject, guard) = self
                .authority
                .lock(grant, operation)
                .ok_or(Failure::Denied)?;
            self.check_assignment(db, grant, operation, &subject, &guard)?;
            Ok((subject, guard))
        };
        let Held {
            mut db,
            subject,
            guard,
        } = self.acquire(grant, operation)?;
        let provenance = self.authority.git_provenance(&guard).cloned();
        let mut state = State::New;
        let begin = step(&mut state, Event::Begin(operation, subject.clone()), update).pop();
        let mut reply = match begin {
            Some(Effect::Inspect) => {
                let author = match &subject {
                    Subject::User => format!("user:{}", self.profile),
                    Subject::Agent { assignment_uuid } if valid_uuid(assignment_uuid) => {
                        format!("agent:{assignment_uuid}")
                    }
                    Subject::Agent { .. } => return Err(Failure::Denied),
                    Subject::Lifecycle => String::new(),
                };
                let result = db
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(unavailable)
                    .and_then(|tx| {
                        let can_present = match operation {
                            Operation::Draft {
                                target,
                                request:
                                    keepdeck_discussions_api::Request::Review { review_uid, .. }
                                    | keepdeck_discussions_api::Request::Talk { review_uid, .. },
                            } => self
                                .authority
                                .can_present(grant, &guard, target, review_uid),
                            _ => false,
                        };
                        let mut facts = rows::inspect(
                            &tx,
                            operation,
                            &author,
                            can_present.then_some(&subject),
                            provenance.as_ref(),
                            &self.counts,
                        )?;
                        let mut guard = Some(guard);
                        if let crate::domain::Facts::Presentation(candidate) = &mut facts {
                            if let Some((older, newer)) = candidate.ancestry_pair() {
                                drop(guard.take());
                                candidate.descends = if older == newer {
                                    Some(true)
                                } else {
                                    self.authority.git_descends(grant, older, newer)
                                };
                            }
                        }
                        let plan = step(&mut state, Event::Loaded(operation, facts), update).pop();
                        // Lists, individual reads and exact replays did no writes.
                        // Their next authority check is at delivery.
                        if let Some(Effect::Answer(reply)) = plan {
                            drop(guard);
                            tx.rollback().map_err(unavailable)?;
                            return reply;
                        }
                        let (result, retry) = match plan {
                            Some(Effect::ReportPublication { receipt, after }) => {
                                drop(guard);
                                let notices = notices::publication_report(&tx, &receipt.id, after.as_deref())?;
                                tx.rollback().map_err(unavailable)?;
                                return Ok(Reply::Publication { receipt, notices });
                            }
                            Some(Effect::Notify(item)) => {
                                drop(guard);
                                let (now, send_guard) = lock(&tx)?;
                                if now != subject {
                                    return Err(Failure::Denied);
                                }
                                let ack = self.authority.notify(grant, &send_guard, &item.notice)
                                    .ok_or(Failure::Denied)?;
                                let plan = step(&mut state, Event::Acknowledged(item, ack), update).pop();
                                (Some(rows::apply(&tx, operation, &author, plan, provenance.as_ref())?), None)
                            }
                            Some(Effect::RetryNotification(item)) => {
                                drop(guard);
                                (None, Some(item))
                            }
                            plan => {
                                let reply = rows::apply(&tx, operation, &author, plan, provenance.as_ref())?;
                                drop(guard);
                                (Some(reply), None)
                            }
                        };
                        let (now, commit_guard) = lock(&tx)?;
                        if now != subject
                            || self.authority.git_provenance(&commit_guard) != provenance.as_ref()
                        {
                            return Err(Failure::Denied);
                        }
                        let mut result = if let (Some(item), Operation::Draft { target, .. }) = (retry, operation) {
                            let presence = self.authority
                                .recipient_presence(&commit_guard, target, std::slice::from_ref(&item.recipient));
                            match presence.as_slice() {
                                [(recipient, Some(presence))] if *recipient == &item.recipient => {
                                    notices::retry(&tx, &item, *presence)?
                                }
                                _ => return Err(Failure::Denied),
                            }
                        } else {
                            result.ok_or(Failure::Unavailable)?
                        };
                        if let Operation::Draft { target, request } = operation {
                            let batch = match (request, &result) {
                                (
                                    Request::Publish { recipients, message, .. },
                                    Reply::Publication { receipt: batch, .. },
                                ) if !recipients.is_empty() => {
                                    tx.execute(
                                        "INSERT INTO notice_batches(id,review,round,author,publication,message)
                                         VALUES(?1,?2,?3,?4,?1,?5)",
                                        rusqlite::params![
                                            batch.id,
                                            batch.review_uid,
                                            batch.round,
                                            author,
                                            message,
                                        ],
                                    ).map_err(unavailable)?;
                                    Some((&batch.id, recipients))
                                }
                                (Request::Notify { recipients, .. }, Reply::Notification { id }) => Some((id, recipients)),
                                _ => None,
                            };
                            if let Some((id, recipients)) = batch {
                                let presence = self.authority
                                    .recipient_presence(&commit_guard, target, recipients);
                                notices::enqueue(&tx, id, recipients, &self.profile, &presence)?;
                            }
                        }
                        if let Reply::Publication { receipt, notices } = &mut result {
                            *notices = notices::publication_report(&tx, &receipt.id, None)?;
                        }
                        let growth = storage::measure(&tx, operation).map_err(unavailable)?;
                        match step(&mut state, Event::Commit(now, operation, growth), update).pop()
                        {
                            Some(Effect::Commit) => tx.commit().map_err(unavailable)?,
                            Some(Effect::Answer(Err(error))) => return Err(error),
                            _ => return Err(Failure::Denied),
                        }
                        Ok(result)
                    });
                if result == Err(Failure::Denied) {
                    return Err(Failure::Denied);
                }
                result
            }
            Some(Effect::Answer(reply)) => {
                drop(guard);
                reply
            }
            _ => return Err(Failure::Denied),
        };
        // A draft is bound to the project instance and its live grant.
        // Storage reports cover multiple projects: keep them serialized
        // with cleanup until delivered so a forgotten project cannot reappear.
        let (now, delivery_guard) = if matches!(operation, Operation::Draft { .. }) {
            drop(db);
            let held = self.acquire(grant, operation)?;
            db = held.db;
            (held.subject, held.guard)
        } else {
            lock(&db)?
        };
        if !matches!(
            step(&mut state, Event::Deliver(now), update).pop(),
            Some(Effect::Deliver)
        ) || self.authority.git_provenance(&delivery_guard) != provenance.as_ref()
        {
            return Err(Failure::Denied);
        }
        if let Ok(Reply::Storage(report)) = &mut reply {
            // Profile usage still counts the bytes awaiting cleanup.
            report.projects.retain(|row| {
                self.authority
                    .storage_project_visible(&delivery_guard, &row.project)
            });
        }
        deliver(reply);
        drop(db);
        Ok(())
    }
}
