use crate::domain::{update, Authority, Effect, Event, State, Subject};
use keepdeck_discussions_api::{Failure, Operation, Reply};
use keepdeck_fsm_runtime::step;
use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

mod notices;
mod rows;
mod storage;

pub struct Store<A> {
    db: Connection,
    authority: A,
    profile: String,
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
            1..=12 => {}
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
        storage::install(&tx, version < 5).map_err(unavailable)?;
        if version < 12 {
            tx.pragma_update(None, "user_version", 12)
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
            db,
            authority,
            profile,
        })
    }

    /// Recheck an agent response encoded outside execute. The host holds
    /// the store mutex through the nonblocking send and pins the original
    /// session inside it, in the same lock order as execute.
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
        rows::assignment(&self.db, resource, review_uid)
            .is_ok_and(|assignment| subject.may_use(assignment.as_ref(), Some(epoch)))
            && send()
    }

    /// Synchronous on the database worker. Deliver directly to the trusted
    /// response sink under the guard. The sink must neither block nor reenter
    /// the authority. A lost grant suppresses even errors revealing existence.
    pub fn execute(
        &mut self,
        grant: &A::Grant,
        operation: &Operation,
        deliver: impl FnOnce(Result<Reply, Failure>),
    ) -> Result<(), Failure> {
        let lock = |db: &Connection| {
            let (subject, guard) = self
                .authority
                .lock(grant, operation)
                .ok_or(Failure::Denied)?;
            if let Some((target, review, epoch)) = crate::domain::requires_implementer(operation) {
                if !self.authority.can_present(grant, &guard, target, review)
                    || !subject.may_use(
                        rows::assignment(db, &target.resource, review)?.as_ref(),
                        epoch,
                    )
                {
                    return Err(Failure::Denied);
                }
            }
            Ok((subject, guard))
        };
        let (subject, guard) = lock(&self.db)?;
        let mut state = State::New;
        let begin = step(&mut state, Event::Begin(operation, subject.clone()), update).pop();
        let reply = match begin {
            Some(Effect::Inspect) => {
                let author = match &subject {
                    Subject::User => format!("user:{}", self.profile),
                    Subject::Agent { assignment_uuid } if valid_uuid(assignment_uuid) => {
                        format!("agent:{assignment_uuid}")
                    }
                    Subject::Agent { .. } => return Err(Failure::Denied),
                    Subject::Lifecycle => String::new(),
                };
                let result = self
                    .db
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(unavailable)
                    .and_then(|tx| {
                        let can_present = match operation {
                            Operation::Draft {
                                target,
                                request:
                                    keepdeck_discussions_api::Request::Review { review_uid, .. },
                            } => self
                                .authority
                                .can_present(grant, &guard, target, review_uid),
                            _ => false,
                        };
                        let facts = rows::inspect(
                            &tx,
                            operation,
                            &author,
                            can_present.then_some(&subject),
                        )?;
                        let plan = step(&mut state, Event::Loaded(operation, facts), update).pop();
                        let publishing = matches!(plan, Some(Effect::Publish));
                        let result = if let Some(Effect::Notify(item)) = plan {
                            drop(guard);
                            let (now, send_guard) = lock(&tx)?;
                            if now != subject {
                                return Err(Failure::Denied);
                            }
                            let ack = self
                                .authority
                                .notify(grant, &send_guard, &item.notice)
                                .ok_or(Failure::Denied)?;
                            let plan =
                                step(&mut state, Event::Acknowledged(item, ack), update).pop();
                            rows::apply(&tx, operation, &author, plan)?
                        } else {
                            let reply = rows::apply(&tx, operation, &author, plan)?;
                            drop(guard);
                            reply
                        };
                        let (now, commit_guard) = lock(&tx)?;
                        if now != subject {
                            return Err(Failure::Denied);
                        }
                        if publishing {
                            notices::enqueue(
                                &tx,
                                operation,
                                &result,
                                &self.profile,
                                |target, recipient| {
                                    self.authority.presence(&commit_guard, target, recipient)
                                },
                            )?;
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
        let (now, _delivery_guard) = lock(&self.db)?;
        if !matches!(
            step(&mut state, Event::Deliver(now), update).pop(),
            Some(Effect::Deliver)
        ) {
            return Err(Failure::Denied);
        }
        deliver(reply);
        Ok(())
    }
}
