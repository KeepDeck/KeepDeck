//! What the app's commands ask of the boards, and the codes they are
//! answered in: an intent's answer, and every read of `domain::read` met as
//! the registry meets an ask. A read answers with the life and the machine's
//! state version it was read at, and the store's revision of the board — the
//! one `task.since` takes next. The rules are the domain's; this reads and
//! hands on.

use std::collections::BTreeMap;
use std::sync::Arc;

use keepdeck_fsm_runtime::request::Response;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::registry::{blocking, on_base, Off, Reading, Registry, Unread};
use crate::domain::change::team_of;
use crate::domain::create::NotCarried;
use crate::domain::machine::{Answer, Intent, NotSaved, Refusal};
use crate::domain::matches::{matches, palette_matches, FoundText, Marked, Matches, PaletteRange};
use crate::domain::mentions::{mentions, Mention};
use crate::domain::model::{Actor, Task, TaskField};
use crate::domain::read::{self, Brief, Candidates, Filters, Found, Full, Hit, Links, Mark, Past, Pick, Plan, PlannedAct, ReadRefusal, Row, Scope, Since, TaskDetails, TaskPast};
use crate::infrastructure::store::{MarkedText, Store, StoreError};

/// How many times more hits a search asks the store for than it keeps —
/// again, as many times more, while too few of them were the caller's.
pub const OVERFETCH: usize = 4;

/// How many documents a person's search reads of the store, the best of
/// them: each costs time under its lock, where writes wait.
pub const SEARCHED_DOCUMENTS: usize = 1_000;

/// A task an intent touched, as it then stood, and what it changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "tasks/")]
pub struct TouchedTask {
    pub task: Task,
    pub changed: Vec<TaskField>,
}

/// An intent's answer, as a command hands it on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum Asked {
    /// Taken, saved or not.
    #[serde(rename_all = "camelCase")]
    Applied {
        /// The board's own revision.
        #[ts(type = "number")]
        rev: u64,
        /// The store's revision of the board: what `task.since` takes next.
        #[ts(type = "number")]
        store_rev: i64,
        unsaved: Option<NotSaved>,
        /// Whether the board goes on trying what is not saved yet
        /// (`NotSaved::retries`); true once it is saved.
        retrying: bool,
        tasks: Vec<TouchedTask>,
        not_carried: Vec<NotCarried>,
    },
    Refused { refusal: Refusal },
    /// The boards are not open: none took it.
    Off,
    /// The addressed board or task could no longer take the intent.
    NotSent,
    /// Its board ended before it answered.
    Unanswered,
}

impl From<Result<Response<Answer>, Off>> for Asked {
    fn from(response: Result<Response<Answer>, Off>) -> Asked {
        match response {
            Err(Off) => Asked::Off,
            Ok(Response::NotSent | Response::Replied(Answer::Stale)) => Asked::NotSent,
            Ok(Response::Unanswered) => Asked::Unanswered,
            Ok(Response::Replied(Answer::Refused { refusal })) => Asked::Refused { refusal },
            Ok(Response::Replied(Answer::Applied { rev, store_rev, unsaved, tasks, not_carried })) => {
                let tasks = tasks.into_iter().map(|touched| TouchedTask { task: (*touched.task).clone(), changed: touched.changed }).collect();
                let retrying = unsaved.as_ref().is_none_or(NotSaved::retries);
                Asked::Applied { rev, store_rev, unsaved, retrying, tasks, not_carried }
            }
        }
    }
}

/// A read's answer: what was read, of which life, at which state version,
/// and the store's revision of the board — none before its first write
/// or for a live list with changes still to be saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct Answered<T> {
    #[ts(type = "number")]
    pub life: u64,
    #[ts(type = "number")]
    pub version: u64,
    #[ts(type = "number | null")]
    pub rev: Option<i64>,
    pub answer: T,
}

impl<T> Answered<T> {
    fn of(reading: &Reading<'_>, answer: T) -> Answered<T> {
        let confirmed = &reading.held.confirmed;
        Answered { life: reading.life, version: reading.version, rev: confirmed.id.as_ref().map(|_| confirmed.store_rev), answer }
    }
}

/// Why a read was not answered: the board's, the read's own, or the store's
/// for a search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "refusal")]
#[ts(export, export_to = "tasks/")]
pub enum NotRead {
    Board(Unread),
    Read(ReadRefusal),
    Store(StoreError),
}

/// The store's refusal of a search, as a read says it: the store off is the
/// boards not open, said one way wherever it is met.
impl From<StoreError> for NotRead {
    fn from(error: StoreError) -> NotRead {
        match error {
            StoreError::Off => NotRead::Board(Unread::Off),
            other => NotRead::Store(other),
        }
    }
}

fn read_out<T>(read: Result<Result<T, ReadRefusal>, Unread>) -> Result<T, NotRead> {
    read.map_err(NotRead::Board)?.map_err(NotRead::Read)
}

/// What an agent reads of its project. Lists and changes default to its team.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum AgentRead {
    List {
        filters: Filters,
        #[ts(optional)]
        scope: Option<Scope>,
    },
    Get { id: String },
    History { id: String, past: Past },
    Since {
        mark: Mark,
        #[ts(optional)]
        scope: Option<Scope>,
    },
    Brief,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum AgentAnswer {
    List {
        tasks: Vec<Row>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        cursor: Option<String>,
    },
    Get { task: Box<Full> },
    History { past: TaskPast },
    Since {
        tasks: Vec<Since>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        cursor: Option<String>,
    },
    Brief { brief: Brief },
}

/// An agent's search of the project: the words, the filters every list
/// is held to, and how many hits at most.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "tasks/")]
pub struct TaskSearch {
    pub query: String,
    #[serde(default)]
    pub filters: Filters,
    #[ts(type = "number")]
    pub limit: usize,
}

/// What the page reads of the task a person has open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum PageRead {
    Details,
    Links,
    Candidates { pick: Pick },
    /// What an act on it would do.
    Plan { act: PlannedAct },
    /// The tasks that name it.
    Mentions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "kebab-case", tag = "kind")]
#[ts(export, export_to = "tasks/")]
pub enum PageAnswer {
    /// Boxed: many times the size of the others.
    Details { task: Box<TaskDetails> },
    Links { links: Links },
    Candidates { candidates: Candidates },
    Plan { plan: Plan },
    Mentions { mentions: Vec<Mention> },
}

/// What the board gives while it is held for a read of the page.
enum Taken {
    Answer(PageAnswer),
    /// The tasks to look through for the ones that name `of`, once the board
    /// is let go.
    Tasks { of: Arc<Task>, tasks: Vec<Arc<Task>> },
}

impl Registry {
    /// Keep the original target even if the registry has to try another life.
    pub async fn intend(&self, project: &str, intent: Intent) -> Asked {
        let make = |ask| intent.clone().asked(ask);
        Asked::from(self.ask(project, make).await)
    }

    /// What `actor` reads on the board of `project`,
    /// its team's roles now being `roster`: the board as it holds it, taken and not yet saved included.
    pub async fn agent_read(&self, project: &str, closing: bool, actor: &Actor, roster: &[String], ask: &AgentRead) -> Result<Answered<AgentAnswer>, NotRead> {
        let team = team_of(actor, None).map_err(|refusal| NotRead::Read(refusal.into()))?;
        let read = self
            .read_for(project, closing, Some(team), |reading| {
                let board = &reading.held.data;
                let confirmed = &reading.held.confirmed;
                let answer = match ask {
                    AgentRead::List { filters, scope } => {
                        let scope = scope.unwrap_or_default();
                        let tasks = read::list(board, actor, roster, team, filters, scope)?;
                        let base = reading.held.list_base();
                        let cursor = base.and_then(|saved| scope.cursor(saved, team));
                        let mut list = Answered::of(&reading, AgentAnswer::List { tasks, cursor });
                        list.rev = base.and(list.rev);
                        return Ok(list);
                    }
                    AgentRead::Get { id } => read::visible(board, id).map(|task| AgentAnswer::Get { task: Box::new(read::full(board, actor, task)) }),
                    AgentRead::History { id, past } => read::history(board, id, past.clone()).map(|past| AgentAnswer::History { past }),
                    AgentRead::Since { mark, scope } => {
                        let scope = scope.unwrap_or_default();
                        read::since(confirmed, actor, team, mark, scope).map(|tasks| AgentAnswer::Since { tasks, cursor: scope.cursor(confirmed, team) })
                    }
                    AgentRead::Brief => read::brief(board, actor, team).map(|brief| AgentAnswer::Brief { brief }),
                };
                answer.map(|answer| Answered::of(&reading, answer))
            })
            .await;
        read_out(read)
    }

    /// The first `limit` of `actor`'s project tasks matching the search's words that
    /// its filters hold, in the store's ranking. The store ranks over the
    /// whole board and sees what was saved: it is asked for more than is
    /// kept, and again for more while too few of the hits passed the
    /// filters and the store had more to give.
    pub async fn search_tasks(&self, project: &str, closing: bool, actor: &Actor, roster: &[String], search: &TaskSearch) -> Result<Answered<Vec<Hit>>, NotRead> {
        let team = team_of(actor, None).map_err(|refusal| NotRead::Read(refusal.into()))?;
        let TaskSearch { query, filters, limit } = search;
        let limit = *limit;
        let mut asked = limit.saturating_mul(OVERFETCH);
        loop {
            let board = self.read_for(project, closing, Some(team), |reading| reading.held.confirmed.id.clone()).await.map_err(NotRead::Board)?;
            // A board the store holds no row of has nothing saved to find.
            let found = match board {
                Some(board) => self.store_search(query, board, asked).await?,
                None => Vec::new(),
            };
            let read = self
                .read_for(project, closing, Some(team), |reading| {
                    read::hits(&reading.held.data, actor, roster, team, filters, &found, limit).map(|hits| Answered::of(&reading, hits))
                })
                .await;
            let answered = read_out(read)?;
            if answered.answer.len() >= limit || found.len() < asked {
                return Ok(answered);
            }
            asked = asked.saturating_mul(OVERFETCH);
        }
    }

    /// The store's hits of `query` on its board `board`, at most `limit`.
    async fn store_search(&self, query: &str, board: String, limit: usize) -> Result<Vec<Found>, StoreError> {
        let query = query.to_string();
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let hits = self.in_store(move |store| store.search(&query, &[board], limit)).await?;
        Ok(hits.into_iter().map(|hit| Found { uid: hit.uid, comment: hit.comment, snippet: hit.snippet }).collect())
    }

    /// The person's search of the whole board of `project`: every team's tasks,
    /// the closed ones too, out of the best `documents` the store has for
    /// `query`.
    pub async fn person_search(&self, project: &str, query: &str, documents: usize) -> Result<Answered<Matches>, NotRead> {
        let board = self.read(project, false, |reading| reading.held.confirmed.id.clone()).await.map_err(NotRead::Board)?;
        let mut found = match board {
            Some(board) => self.store_search_marked(query, board, documents.saturating_add(1)).await?,
            None => Vec::new(),
        };
        let more = found.len() > documents;
        found.truncate(documents);
        self.read(project, false, |reading| Answered::of(&reading, Matches { hits: matches(&reading.held.data, query, &found), more, next: None })).await.map_err(NotRead::Board)
    }

    /// Take only references under the board's lock. The search reads their
    /// texts off the runtime threads and answers at that snapshot's version.
    pub async fn palette_search(&self, project: &str, query: String, teams: BTreeMap<String, String>, range: PaletteRange) -> Result<Answered<Matches>, NotRead> {
        let snapshot = self.read(project, false, |reading| Answered::of(&reading, reading.held.data.clone())).await.map_err(NotRead::Board)?;
        let Answered { life, version, rev, answer: board } = snapshot;
        let answer = blocking(move || palette_matches(&board, &query, &teams, &range)).await;
        Ok(Answered { life, version, rev, answer })
    }

    /// The store's hits of `query` on its board `board` with their texts, at
    /// most `limit`.
    async fn store_search_marked(&self, query: &str, board: String, limit: usize) -> Result<Vec<FoundText>, StoreError> {
        let query = query.to_string();
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let hits = self.in_store(move |store| store.search_marked(&query, &board, limit)).await?;
        let marked = |MarkedText { text, marks }| Marked { text, marks };
        Ok(hits.into_iter().map(|hit| FoundText { uid: hit.uid, comment: hit.comment, title: hit.title.map(marked), text: marked(hit.text) }).collect())
    }

    /// What `ask` reads of the store, off the runtime's threads.
    async fn in_store<T: Send + 'static>(&self, ask: impl FnOnce(&mut Store) -> Result<T, StoreError> + Send + 'static) -> Result<T, StoreError> {
        on_base(self.base(), move |base| base.with_store(ask)).await
    }

    /// What the page reads of the task `id` a person has open on the board
    /// of `project`. Its mentions are looked for with the board let go: it holds
    /// no change up for the time all its texts take.
    pub async fn page_read(&self, project: &str, id: &str, ask: PageRead) -> Result<Answered<PageAnswer>, NotRead> {
        let read = self
            .read(project, false, |reading| {
                let board = &reading.held.data;
                let task = read::visible(board, id)?;
                let taken = match ask {
                    PageRead::Details => Taken::Answer(PageAnswer::Details { task: Box::new(TaskDetails::of(board, task)) }),
                    PageRead::Links => Taken::Answer(PageAnswer::Links { links: Links::of(board, task) }),
                    PageRead::Candidates { pick } => Taken::Answer(PageAnswer::Candidates { candidates: read::candidates(board, task, pick) }),
                    PageRead::Plan { act } => Taken::Answer(PageAnswer::Plan { plan: Plan::of(board, task, act)? }),
                    PageRead::Mentions => Taken::Tasks { of: Arc::clone(task), tasks: board.tasks().to_vec() },
                };
                Ok(Answered::of(&reading, taken))
            })
            .await;
        let Answered { life, version, rev, answer } = read_out(read)?;
        let answer = match answer {
            Taken::Answer(answer) => answer,
            Taken::Tasks { of, tasks } => PageAnswer::Mentions { mentions: blocking(move || mentions(&tasks, &of)).await },
        };
        Ok(Answered { life, version, rev, answer })
    }

    /// The keys a task the person makes now under `epic` or none,
    /// could wait on.
    pub async fn new_blockers(&self, project: &str, epic: Option<&str>) -> Result<Answered<Vec<String>>, NotRead> {
        self.read(project, false, |reading| Answered::of(&reading, read::new_task_candidates(&reading.held.data, epic))).await.map_err(NotRead::Board)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An intent's answer, taken with `unsaved`, as its command hears it.
    fn asked(unsaved: Option<NotSaved>) -> Asked {
        Asked::from(Ok(Response::Replied(Answer::Applied { rev: 1, store_rev: 1, unsaved, tasks: vec![], not_carried: vec![] })))
    }

    #[test]
    fn an_intent_s_answer_says_whether_what_is_not_saved_is_tried_again() {
        let retrying = |asked: Asked| matches!(asked, Asked::Applied { retrying: true, .. });
        assert!(retrying(asked(None)), "saved");
        assert!(retrying(asked(Some(NotSaved::Unknown))), "a lost outcome is sent again");
        assert!(retrying(asked(Some(NotSaved::Busy))));
        assert!(!retrying(asked(Some(NotSaved::Forgotten))), "nothing more is written for a forgotten project");
        assert!(!retrying(asked(Some(NotSaved::Invalid { detail: "bad".into() }))), "a broken invariant is not tried again");
    }
}
