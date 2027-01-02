//! Open a public round in the checkout already selected by the page.
use super::*;
use keepdeck_discussions_api::ReviewRound;
use keepdeck_git_operations::{
    domain::wire::{GitCommitPage, GitCommitRange, GitComparison},
    infrastructure::{
        review::{Pair, Unopened},
        review_access::RecordedRound,
    },
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum RoundQuery {
    Open {
        version: String,
        current: ReviewRound,
        cursor: Option<String>,
        attempt: u64,
    },
    Compare {
        version: String,
        selection: String,
        index: u32,
        attempt: u64,
    },
    Review {
        version: String,
        selection: String,
        snapshot: String,
        action: Action,
    },
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum ResultBody {
    Page {
        #[serde(flatten)]
        page: GitCommitPage,
        snapshot: String,
    },
    Comparison(GitComparison),
    Review(Response),
}

struct Job<'a> {
    service: &'a Discussions,
    page: u64,
    deadline: Instant,
    scope: ReviewAccess,
    checkout: Checkout,
}

impl Job<'_> {
    fn caller(&self) -> Caller {
        Caller::User {
            page: self.page,
            scope: Some(Box::new(self.scope.clone())),
        }
    }

    fn source(&self, current: &ReviewRound) -> Result<(Presentation, GitProvenance), Failure> {
        let target = stored_target(&self.scope, &self.checkout)?;
        let request = Request::CurrentRoundSource {
            current: current.clone(),
        };
        let (ticket, _held) =
            self.service
                .approve(self.caller(), target, request, self.deadline)?;
        let mut reply = Err(Failure::Unavailable);
        self.service.execute_stored(
            ticket,
            self.scope.checkout().ok_or(Failure::Denied)?,
            None,
            |value| reply = value,
        )?;
        match reply? {
            Reply::CurrentRoundSource {
                presentation,
                provenance,
            } => Ok((presentation, provenance)),
            _ => Err(Failure::Unavailable),
        }
    }

    fn validate(&self, round: &RecordedRound) -> Result<(), Failure> {
        let (presentation, provenance) = self.source(&round.current)?;
        if presentation != round.pair.presentation() || &provenance != round.pair.source().as_ref()
        {
            return Err(Failure::Conflict);
        }
        Ok(())
    }

    fn open(
        &self,
        current: ReviewRound,
        version: String,
        cancel: &AtomicBool,
    ) -> Result<RecordedRound, Failure> {
        let (presentation, provenance) = self.source(&current)?;
        let pair = Pair::new(Arc::new(provenance)).map_err(|_| Failure::Missing)?;
        if presentation != pair.presentation() {
            return Err(Failure::Conflict);
        }
        let stop = || cancel.load(Ordering::Acquire) || Instant::now() >= self.deadline;
        let shelf = self.scope.recorded_shelf()?;
        let files = pair
            .files(&shelf, &stop, cancel, || {
                self.scope
                    .checkout()
                    .ok_or(Unopened::Git(GitFailure::Revoked))
            })
            .map_err(unopened)?;
        Ok(RecordedRound {
            current,
            version,
            pair,
            files,
        })
    }

    fn page(
        &self,
        key: String,
        selection: String,
        round: &RecordedRound,
        from: u32,
    ) -> Result<ResultBody, Failure> {
        let changes = round.files.page(from).map_err(git_failure)?;
        let end = from + changes.len() as u32;
        let next = ((end as usize) < round.files.len()).then(|| format!("{selection}:{end}"));
        let source = round.pair.source();
        let Presentation::Git { snapshot } = round.pair.presentation() else {
            return Err(Failure::Missing);
        };
        Ok(ResultBody::Page {
            page: GitCommitPage {
                scope: key,
                version: round.version.clone(),
                range: GitCommitRange {
                    commit: source.after.clone().ok_or(Failure::Missing)?,
                    parent: source.before.clone(),
                },
                selection,
                changes,
                next,
            },
            snapshot,
        })
    }

    fn compare(
        &self,
        key: String,
        round: &RecordedRound,
        index: u32,
        cancel: &AtomicBool,
    ) -> Result<ResultBody, Failure> {
        let file = round
            .files
            .get(index)
            .map_err(git_failure)?
            .ok_or(Failure::Invalid)?;
        let mut comparison = round
            .pair
            .file(&self.checkout, &file, cancel)
            .map_err(git_failure)?
            .into_comparison();
        comparison.scope = key;
        comparison.version = round.version.clone();
        Ok(ResultBody::Comparison(comparison))
    }

    fn review(
        self,
        round: &RecordedRound,
        snapshot: String,
        action: Action,
    ) -> Result<ResultBody, Failure> {
        let action = action.prepare();
        action.bound_to_recorded_round(&round.current)?;
        let cancel = AtomicBool::new(false);
        round
            .pair
            .check(&self.checkout, &cancel)
            .map_err(unopened)?;
        let selection = Selection::Recorded {
            source: round.pair.source().clone(),
            file: None,
            latest: false,
        };
        let file = self
            .scope
            .open(&self.checkout, &selection, &cancel)
            .map_err(git_failure)?;
        let target = Target {
            resource: Resource {
                workspace: self.scope.target().workspace.0.clone(),
                instance: self.scope.target().instance.clone(),
                source: file.source().clone(),
            },
            presentation: file.presentation(),
        };
        let file = Rc::new(file);
        let request = file.request(Some(&snapshot), action)?;
        let (ticket, _held) =
            self.service
                .approve(self.caller(), target, request, self.deadline)?;
        let mut out = Err(Failure::Unavailable);
        self.service.execute_git(
            ticket,
            self.checkout,
            selection,
            Some(file.clone()),
            |reply| out = reply,
        )?;
        let reply = out?;
        if let Reply::Review(read) = &reply {
            if read.current != round.current || read.presentation != round.pair.presentation() {
                return Err(Failure::Conflict);
            }
        }
        Ok(ResultBody::Review(Response {
            answer: file.answer(reply, &Author::User)?,
            recipients: Vec::new(),
        }))
    }
}

fn git_failure(why: GitFailure) -> Failure {
    match why {
        GitFailure::Revoked | GitFailure::Changed => Failure::Denied,
        _ => Failure::Unavailable,
    }
}

fn unopened(why: Unopened) -> Failure {
    match why {
        Unopened::Closed(_) => Failure::Missing,
        Unopened::Git(why) => git_failure(why),
    }
}

enum Read {
    Open {
        current: ReviewRound,
        version: String,
    },
    Page(u32),
    Compare(u32),
}

enum Work {
    Read(Read),
    Review { snapshot: String, action: Action },
}

pub(in crate::discussions) struct Completion {
    selection: String,
    cancel: Option<Arc<AtomicBool>>,
    result: Result<(ResultBody, Option<Arc<RecordedRound>>), Failure>,
}

/// Check the exact database record and the pinned objects on both reads and
/// cache hits. Keep a new list only when the page can still receive it.
fn read(
    job: Job<'_>,
    key: String,
    selection: String,
    opened: Option<Arc<RecordedRound>>,
    read: Read,
    cancel: &AtomicBool,
) -> Result<(ResultBody, Option<Arc<RecordedRound>>), Failure> {
    let (answer, new) = match read {
        Read::Open { current, version } => {
            let round = job.open(current, version, cancel)?;
            let answer = job.page(key, selection, &round, 0)?;
            (answer, Some(Arc::new(round)))
        }
        Read::Page(from) => {
            let round = opened.as_deref().ok_or(Failure::Unavailable)?;
            job.validate(round)?;
            (job.page(key, selection, round, from)?, None)
        }
        Read::Compare(index) => {
            let round = opened.as_deref().ok_or(Failure::Unavailable)?;
            job.validate(round)?;
            round.pair.check(&job.checkout, cancel).map_err(unopened)?;
            (job.compare(key, round, index, cancel)?, None)
        }
    };
    let round = new
        .as_ref()
        .or(opened.as_ref())
        .ok_or(Failure::Unavailable)?;
    round.pair.check(&job.checkout, cancel).map_err(unopened)?;
    job.validate(round)?;
    Ok((answer, new))
}

pub(in crate::discussions) fn run(
    service: &Discussions,
    access: &ReviewAccess,
    key: String,
    page: u64,
    deadline: Instant,
    query: RoundQuery,
) -> Result<Completion, Failure> {
    let (scope, selection, work, cancel, opened) = match query {
        RoundQuery::Open {
            version,
            current,
            cursor: None,
            attempt,
        } => {
            let (scope, selection, cancel) = access.start_recorded(attempt)?;
            (
                scope,
                selection,
                Work::Read(Read::Open { current, version }),
                Some(cancel),
                None,
            )
        }
        RoundQuery::Open {
            version,
            current,
            cursor: Some(cursor),
            attempt,
        } => {
            let (selection, from) = cursor.split_once(':').ok_or(Failure::Invalid)?;
            let from = from.parse::<u32>().map_err(|_| Failure::Invalid)?;
            let (scope, round) = access.recorded(selection, &version)?;
            if current != round.current || from == 0 || from as usize >= round.files.len() {
                return Err(Failure::Invalid);
            }
            let cancel = scope.read_recorded(attempt)?;
            (
                scope,
                selection.to_owned(),
                Work::Read(Read::Page(from)),
                Some(cancel),
                Some(round),
            )
        }
        RoundQuery::Compare {
            version,
            selection,
            index,
            attempt,
        } => {
            let (scope, round) = access.recorded(&selection, &version)?;
            let cancel = scope.read_recorded(attempt)?;
            (
                scope,
                selection,
                Work::Read(Read::Compare(index)),
                Some(cancel),
                Some(round),
            )
        }
        RoundQuery::Review {
            version,
            selection,
            snapshot,
            action,
        } => {
            let (scope, round) = access.recorded(&selection, &version)?;
            (
                scope,
                selection,
                Work::Review { snapshot, action },
                None,
                Some(round),
            )
        }
    };
    let result = (|| {
        let checkout = scope.checkout().ok_or(Failure::Denied)?;
        let job = Job {
            service,
            page,
            deadline,
            scope,
            checkout,
        };
        match work {
            Work::Read(work) => read(
                job,
                key,
                selection.clone(),
                opened,
                work,
                cancel.as_deref().ok_or(Failure::Unavailable)?,
            ),
            Work::Review { snapshot, action } => {
                let round = opened.as_deref().ok_or(Failure::Unavailable)?;
                job.validate(round)?;
                Ok((job.review(round, snapshot, action)?, None))
            }
        }
    })();
    Ok(Completion {
        selection,
        cancel,
        result,
    })
}

pub(in crate::discussions) fn deliver(
    service: &Discussions,
    access: &ReviewAccess,
    page: u64,
    deadline: Instant,
    completion: Completion,
) -> Result<ResultBody, Failure> {
    let state = service.access.lifecycle.borrow();
    let mut held = access
        .hold(state.value.live_roots())
        .ok_or(Failure::Denied)?;
    if page != state.value.page || Instant::now() >= deadline {
        return Err(Failure::Denied);
    }
    let Completion {
        selection,
        cancel,
        result,
    } = completion;
    if !held.holds_recorded(&selection)
        || cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire))
    {
        return Err(Failure::Unavailable);
    }
    let (body, new) = result?;
    if let Some(round) = new {
        held.keep_recorded(&selection, round)?;
    }
    Ok(body)
}

#[tauri::command]
pub(crate) async fn review_recorded<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    git: tauri::State<'_, GitOperations>,
    service: tauri::State<'_, Discussions>,
    owner: String,
    key: String,
    query: RoundQuery,
) -> Result<ResultBody, Failure> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(Failure::Denied);
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let page = service.access.lifecycle.borrow().value.page;
    let access = git
        .review_access(owner, key.clone())
        .await
        .map_err(|_| Failure::Denied)?;
    let db = service.inner().clone();
    let scope = access.clone();
    let answer =
        tauri::async_runtime::spawn_blocking(move || run(&db, &scope, key, page, deadline, query))
            .await
            .map_err(|_| Failure::Unavailable)??;
    deliver(&service, &access, page, deadline, answer)
}

#[tauri::command]
pub(crate) fn cancel_recorded_review_read<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    git: tauri::State<'_, GitOperations>,
    owner: String,
    key: String,
    attempt: u64,
) -> Result<(), Failure> {
    if webview.label() != crate::window_frame::MAIN {
        return Err(Failure::Denied);
    }
    git.cancel_recorded(&owner, &key, attempt);
    Ok(())
}
