//! Blocking worker. Neither Git nor the Store runs under the bridge lock.
//! The store's sink only transfers a local value. Serialize it outside all
//! guards, then pin the original grant and both publications for try_send.
use super::*;
use crate::mcp::git::Origin;
use keepdeck_discussions_api::{Draft, Given, Mark, Revision, Slice};
use keepdeck_git::compare::{
    list::{List, StatusListing},
    range::Error as ListError,
};
use keepdeck_git_operations::{
    domain::{
        pair::{Closed, Ends},
        reading::{At, Facts, Name, Reading},
        talk::{self, Cut, Resume},
        wire::{GitFailure, GitName},
    },
    infrastructure::review::{branch, changes, Files, Listed, Pane, Unopened},
};
use serde_json::{json, Value};
use std::ops::Range;

/// Bytes of one decoded answer to a read of code or of the list of files.
const ANSWER: usize = 16 * 1024;
/// Bytes kept for the keys an answer adds to its head.
const KEYS: usize = 64;
const CHANGES: usize = 100;

/// Bytes of what one key remembers of a listed file, and of all keys. A file
/// with a longer name is looked up in its list instead.
const RECORD: usize = 4096;
pub(super) const RECORDS: usize = 64 * RECORD;

/// What a key of an open file stands for.
#[derive(Clone)]
pub(super) enum Known {
    Local(Selection, Presentation),
    Listed {
        pair: Arc<Pair>,
        index: u32,
        file: Option<Arc<Listed>>,
    },
}

impl Known {
    fn presentation(&self) -> Presentation {
        match self {
            Self::Local(_, presentation) => presentation.clone(),
            Self::Listed { pair, .. } => pair.presentation(),
        }
    }

    fn size(&self) -> usize {
        match self {
            Self::Listed {
                file: Some(file), ..
            } => file.size(),
            _ => 0,
        }
    }
}

fn recorded(pair: &Pair, file: Option<Arc<Listed>>) -> Selection {
    Selection::Recorded {
        source: pair.source().clone(),
        file,
        latest: false,
    }
}

/// Where the rest of an answer starts. It names what the first part was read
/// from. That stays as it was, or is read again and must be the same version,
/// so the parts never mix two.
#[derive(Clone)]
pub(super) enum More {
    Changes(LocalPage),
    Files {
        comparison: String,
        pair: Arc<Pair>,
        from: u32,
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
    /// Published text never changes. What is added later is for updates.
    Talk {
        review_uid: String,
        slice: Slice,
        from: Given,
        cut: Option<Cut>,
        mark: Mark,
    },
    Drafts {
        review_uid: String,
        before: Option<u32>,
        from: Option<Resume>,
    },
}

#[derive(Clone)]
pub(super) struct LocalPage {
    key: [u8; 32],
    version: String,
    from: usize,
}

fn change_row(index: usize, path: &GitName, staged: char, unstaged: char) -> Value {
    let mut row = json!(Name::from(path));
    row["index"] = json!(index);
    row["staged"] = json!(staged);
    row["unstaged"] = json!(unstaged);
    row
}

fn local_failure(error: ListError) -> Failure {
    match error {
        ListError::Stale => Failure::Conflict,
        _ => Failure::Unavailable,
    }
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

fn unopened(why: Unopened) -> Failure {
    match why {
        Unopened::Closed(_) => Failure::Unavailable,
        Unopened::Git(why) => failure(why),
    }
}

/// What confirms a saved text without sending it back. It is also how the
/// text is named when it is published.
fn receipt(draft: Draft) -> Value {
    json!(Revision {
        message_id: draft.message.message_id,
        version: draft.version,
    })
}

fn encoded(item: &talk::Item) -> usize {
    json!(item).to_string().len()
}

/// As many rows as fit into `room` bytes of JSON. The first always does.
fn fill(
    mut room: usize,
    rows: impl Iterator<Item = Result<Value, Failure>>,
) -> Result<Vec<Value>, Failure> {
    let mut taken = Vec::new();
    for row in rows.take(CHANGES) {
        let row = row?;
        let size = row.to_string().len() + 1;
        if !taken.is_empty() && size > room {
            break;
        }
        room = room.saturating_sub(size);
        taken.push(row);
    }
    Ok(taken)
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

    /// Ask the store about work for which no file is open.
    fn stored(&self, request: Request) -> Result<Reply, Failure> {
        let ticket = self.ticket(Presentation::Unavailable, request)?;
        let mut reply = Err(Failure::Unavailable);
        let checkout = self.mount.checkout.clone();
        self.service
            .execute_stored(ticket, checkout, None, |answer| reply = answer)?;
        reply
    }

    fn reader(&self) -> Author {
        Author::Agent {
            assignment_uuid: self.lease.seat.assignment.clone(),
        }
    }

    fn talk(
        &self,
        review_uid: String,
        slice: Slice,
        from: Given,
        cut: Option<Cut>,
        until: Option<Mark>,
    ) -> Result<Value, Failure> {
        let request = Request::Talk {
            review_uid: review_uid.clone(),
            slice: slice.clone(),
            after: from,
            until,
            room: ANSWER,
        };
        let Reply::Talk(part) = self.stored(request)? else {
            return Err(Failure::Unavailable);
        };
        let mark = part.mark;
        let mut head = json!({"number":part.number,"round":part.round});
        if let Some(round) = part.linked_round {
            head["linkedRound"] = json!(round);
        }
        if let Some(epoch) = &part.assignment_epoch {
            head["assignmentEpoch"] = json!(epoch);
        }
        match &slice {
            Slice::Thread { .. } => {}
            _ if part.linked_thread.is_some() => head["linkedThread"] = json!(part.linked_thread),
            Slice::Since(seen) if seen.round != part.round => {
                head["newRound"] = json!(true);
                head["since"] = json!(talk::mark(mark));
            }
            _ => head["since"] = json!(talk::mark(mark)),
        }
        self.answer(head, |head, room| {
            let (items, next) = talk::talk(part, &self.reader(), from, cut, room, encoded)?;
            head["items"] = json!(items);
            // Only a reader of every part has come as far as the mark.
            if next.is_some() && head.get("since").is_some() {
                head["since"] = Value::Null;
            }
            Ok(next.map(|(from, cut)| More::Talk {
                review_uid,
                slice,
                from,
                cut,
                mark,
            }))
        })
    }

    fn past_drafts(
        &self,
        review_uid: String,
        before: Option<u32>,
        from: Option<Resume>,
    ) -> Result<Value, Failure> {
        let request = Request::PastDrafts {
            review_uid: review_uid.clone(),
            before,
        };
        let Reply::Drafts {
            items,
            before: older,
        } = self.stored(request)?
        else {
            return Err(Failure::Unavailable);
        };
        self.answer(json!({}), |head, room| {
            let (items, rest) = talk::drafts(items, from, room, encoded)?;
            head["items"] = json!(items);
            let next = match (rest, older) {
                (Some(rest), _) => Some((before, Some(rest))),
                (None, Some(older)) => Some((Some(older), None)),
                (None, None) => None,
            };
            Ok(next.map(|(before, from)| More::Drafts {
                review_uid,
                before,
                from,
            }))
        })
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
        let known = self.lease.files.find(key)?.ok_or(Failure::Denied)?;
        let (selection, presentation) = self.selection(known)?;
        self.unchanged(selection, presentation)
    }

    fn selection(&self, known: Known) -> Result<(Selection, Presentation), Failure> {
        let presentation = known.presentation();
        let selection = match known {
            Known::Local(selection, _) => selection,
            Known::Listed { pair, index, file } => {
                let file = match file {
                    Some(file) => file,
                    None => {
                        let files = self.files(&pair, false).map_err(unopened)?;
                        let file = files.get(index).map_err(failure)?;
                        Arc::new(file.ok_or(Failure::Conflict)?)
                    }
                };
                recorded(&pair, Some(file))
            }
        };
        Ok((selection, presentation))
    }

    fn unchanged(
        &self,
        selection: Selection,
        presentation: Presentation,
    ) -> Result<(ReviewFile, Selection, Presentation), Failure> {
        let file = self.file(&selection)?;
        if file.presentation() != presentation {
            return Err(Failure::Conflict);
        }
        Ok((file, selection, presentation))
    }

    /// What a review action is about: one file, or a comparison as a whole.
    fn subject(
        &self,
        key: &str,
        request: &Request,
    ) -> Result<(ReviewFile, Selection, Presentation), Failure> {
        let (mut selection, presentation) = match self.lease.files.find(key)? {
            Some(known) => self.selection(known)?,
            None => {
                let pair = self.lease.comparisons.find(key)?.ok_or(Failure::Denied)?;
                (recorded(&pair, None), pair.presentation())
            }
        };
        if let Selection::Recorded { latest, .. } = &mut selection {
            *latest = matches!(request, Request::Present { .. });
        }
        self.unchanged(selection, presentation)
    }

    /// What the agent was shown under a key. It owes nothing to the files of
    /// today: a write checks them by itself, in `reopen`.
    fn reading<T>(
        &self,
        key: &str,
        read: impl Fn(Presentation, &Reading) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let known = self.lease.files.find(key)?.ok_or(Failure::Denied)?;
        if let Some(answer) = self
            .lease
            .readings
            .visit(key, |reading| read(known.presentation(), reading))?
        {
            return answer;
        }
        let (file, _, presentation) = self.reopen(key)?;
        let reading = Reading::new(file.into_comparison());
        let answer = read(presentation, &reading)?;
        self.hold(key, reading)?;
        Ok(answer)
    }

    fn hold(&self, key: &str, reading: Reading) -> Result<(), Failure> {
        let key = key.to_owned();
        let size = [reading.text_bytes(), reading.run_bytes() + key.capacity()];
        self.lease.readings.keep_sized(key, size, reading)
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

    /// Opening observes the checkout again. Reading on can use the list the
    /// cursor names, or recover it only from the same observation.
    fn changes(&self, next: Option<LocalPage>) -> Result<Value, Failure> {
        let stop =
            || self.cancel.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline;
        let shelf = &self.lease.shelf;
        let kept = || {
            let page = next.as_ref()?;
            let list = shelf.local(page.key)?;
            Some(self.local_page(page.clone(), &list))
        };
        if let Some(answer) = kept() {
            return answer;
        }
        let observation = shelf.observe_local(&stop).map_err(local_failure)?;
        // A concurrent request may have made this list while we waited.
        if let Some(answer) = kept() {
            return answer;
        }
        let state = changes(self.mount.checkout()?).map_err(failure)?;
        if next
            .as_ref()
            .is_some_and(|page| page.version != state.version)
        {
            return Err(Failure::Conflict);
        }
        let rows = state.changes.iter().map(|change| {
            let path = match &change.path {
                GitName::Text(text) => text.as_bytes(),
                GitName::Raw { bytes } => bytes.as_slice(),
            };
            (path, change.staged, change.unstaged)
        });
        let status = StatusListing::measure(&state.version, rows, &stop).map_err(local_failure)?;
        let key = status.key();
        if next.as_ref().is_some_and(|page| page.key != key) {
            return Err(Failure::Conflict);
        }
        let page = LocalPage {
            key,
            version: state.version,
            from: next.map_or(0, |page| page.from),
        };
        let list = observation.save(status, &stop).map_err(local_failure)?;
        if let Some(list) = list {
            return self.local_page(page, &list);
        }
        // The observation is already available. Only project the rows this
        // answer can use, and leave the cursor independent of storage.
        let rows = state
            .changes
            .iter()
            .enumerate()
            .skip(page.from)
            .take(CHANGES);
        self.changes_page(
            page,
            state.changes.len(),
            rows.map(|(index, row)| Ok(change_row(index, &row.path, row.staged, row.unstaged))),
        )
    }

    fn local_page(&self, page: LocalPage, list: &List) -> Result<Value, Failure> {
        let rows = (page.from..).zip(list.local_rows(page.from, CHANGES));
        self.changes_page(
            page,
            list.len(),
            rows.map(|(index, row)| {
                let row = row.map_err(local_failure)?;
                Ok(change_row(
                    index,
                    &GitName::from(row.path),
                    row.staged,
                    row.unstaged,
                ))
            }),
        )
    }

    fn changes_page(
        &self,
        mut page: LocalPage,
        total: usize,
        rows: impl Iterator<Item = Result<Value, Failure>>,
    ) -> Result<Value, Failure> {
        let head = json!({"version":page.version,"total":total});
        self.answer(head, |head, room| {
            let rows = fill(room, rows)?;
            page.from += rows.len();
            head["changes"] = json!(rows);
            Ok((page.from < total).then_some(More::Changes(page)))
        })
    }

    /// The changed files of two commits. Git lists them once for as long as
    /// the session has room for the list. Only a `fresh` request names a lost
    /// commit while the list is there, and tries a failed disk again.
    fn files(&self, pair: &Pair, fresh: bool) -> Result<Files, Unopened> {
        let shelf = &self.lease.shelf;
        let cancel = &self.cancel.cancelled;
        let stop = || cancel.load(Ordering::Acquire) || Instant::now() >= self.deadline;
        let checkout = || {
            let checkout = self.mount.checkout();
            checkout.map_err(|_| Unopened::Git(GitFailure::Unavailable))
        };
        if fresh {
            pair.start_anew(shelf);
        }
        let mut listed = false;
        let files = pair.files(shelf, &stop, cancel, || {
            listed = true;
            checkout()
        })?;
        if fresh && !listed {
            pair.check(&checkout()?, cancel)?;
        }
        Ok(files)
    }

    fn compare(&self, origin: Origin) -> Result<Value, Failure> {
        let new = || uuid::Uuid::new_v4().to_string();
        let closed = |ends: Option<Ends>, why: Closed| {
            Ok(json!({"comparison":null,"reason":why,"source":ends}))
        };
        let (key, source) = match origin {
            Origin::Opened(key) => {
                let known = self.lease.comparisons.find(&key)?;
                (key, known.ok_or(Failure::Denied)?.source().clone())
            }
            Origin::Base(base) => {
                let now = branch(self.mount.checkout()?, &base, &self.cancel.cancelled);
                match now {
                    Ok(source) => (new(), Arc::new(source)),
                    Err(Unopened::Closed(why)) => return closed(None, why),
                    Err(Unopened::Git(why)) => return Err(failure(why)),
                }
            }
            Origin::Round(current) => match self.stored(Request::RoundSource { current })? {
                Reply::RoundSource(Some(source)) => (new(), Arc::new(source)),
                Reply::RoundSource(None) => return closed(None, Closed::SourceUnknown),
                _ => return Err(Failure::Unavailable),
            },
        };
        let ends = Ends::from(&*source);
        let opened = Pair::new(source).map_err(Unopened::from);
        let opened = opened.and_then(|pair| Ok((self.files(&pair, true)?, pair)));
        match opened {
            Ok((files, pair)) => self.page(key, Arc::new(pair), &files, Some(ends), 0),
            Err(Unopened::Closed(why)) => closed(Some(ends), why),
            Err(Unopened::Git(why)) => Err(failure(why)),
        }
    }

    /// One part of the list. Its key opens these files even when others have
    /// taken its place since the part before.
    fn page(
        &self,
        key: String,
        pair: Arc<Pair>,
        files: &Files,
        ends: Option<Ends>,
        from: u32,
    ) -> Result<Value, Failure> {
        let Presentation::Git { snapshot } = pair.presentation() else {
            return Err(Failure::Invalid);
        };
        let mut head = json!({"comparison":key,"snapshot":snapshot,"total":files.len()});
        if let Some(ends) = ends {
            head["source"] = json!(ends);
        }
        self.lease.comparisons.keep(key.clone(), 0, pair.clone())?;
        self.answer(head, |head, room| {
            let rows = files
                .rows(from, CHANGES)
                .map(|file| file.map(|file| json!(file.entry())).map_err(failure));
            let rows = fill(room, rows)?;
            let end = from + rows.len() as u32;
            head["files"] = json!(rows);
            Ok(((end as usize) < files.len()).then_some(More::Files {
                comparison: key,
                pair,
                from: end,
            }))
        })
    }

    /// Open one file under a new key and give its first part.
    fn show(&self, file: ReviewFile, known: Known) -> Result<Value, Failure> {
        let presentation = file.presentation();
        let key = uuid::Uuid::new_v4().to_string();
        self.lease.files.keep(key.clone(), known.size(), known)?;
        let pair = file.into_comparison();
        let facts = Reading::facts(&pair);
        let reading = Reading::new(pair);
        let answer = self.diff(&key, presentation, &reading, None, Some(facts))?;
        self.hold(&key, reading)?;
        Ok(answer)
    }

    fn diff(
        &self,
        key: &str,
        presentation: Presentation,
        reading: &Reading,
        at: Option<At>,
        facts: Option<[Option<Facts>; 2]>,
    ) -> Result<Value, Failure> {
        let Presentation::Git { snapshot } = presentation else {
            return Err(Failure::Invalid);
        };
        let mut head = json!({"file":key,"snapshot":snapshot});
        if let Some([before, after]) = facts {
            head["before"] = json!(before);
            head["after"] = json!(after);
        }
        self.answer(head, |head, room| {
            let (outcome, blocks, next) = reading.blocks(at, room);
            head["diff"] = json!(outcome);
            head["blocks"] = json!(blocks);
            Ok(next.map(|at| More::Diff {
                file: key.to_owned(),
                at,
            }))
        })
    }

    fn lines(
        &self,
        key: String,
        side: Pane,
        range: Range<u32>,
        at: Option<At>,
    ) -> Result<Value, Failure> {
        self.reading(&key, |_, reading| {
            self.answer(json!({"file":key,"side":side}), |head, room| {
                let (part, next) = reading
                    .passage(side, range.clone(), at, room)
                    .ok_or(Failure::Invalid)?;
                head["part"] = json!(part);
                Ok(next.map(|at| More::Lines {
                    file: key.clone(),
                    side,
                    range: range.clone(),
                    at,
                }))
            })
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
                let presentation = file.presentation();
                self.show(file, Known::Local(selection, presentation))
            }
            Intent::Compare(origin) => self.compare(origin),
            Intent::File { comparison, index } => {
                let known = self.lease.comparisons.find(&comparison)?;
                let pair = known.ok_or(Failure::Denied)?;
                let files = self.files(&pair, false).map_err(unopened)?;
                let listed = files.get(index).map_err(failure)?;
                let listed = listed.ok_or(Failure::Invalid)?;
                let checkout = self.mount.checkout()?;
                let file = pair
                    .file(&checkout, &listed, &self.cancel.cancelled)
                    .map_err(failure)?;
                let fits = listed.size() <= RECORD;
                let known = Known::Listed {
                    pair,
                    index,
                    file: fits.then(|| Arc::new(listed)),
                };
                self.show(file, known)
            }
            Intent::Lines {
                file,
                side,
                first,
                end,
            } => self.lines(file, side, first..end, None),
            Intent::More { cursor } => {
                match self.lease.cursors.find(&cursor)?.ok_or(Failure::Denied)? {
                    More::Changes(page) => self.changes(Some(page)),
                    More::Files {
                        comparison,
                        pair,
                        from,
                    } => {
                        let files = self.files(&pair, false).map_err(unopened)?;
                        self.page(comparison, pair, &files, None, from)
                    }
                    More::Diff { file: key, at } => self.reading(&key, |presentation, reading| {
                        self.diff(&key, presentation, reading, Some(at), None)
                    }),
                    More::Lines {
                        file,
                        side,
                        range,
                        at,
                    } => self.lines(file, side, range, Some(at)),
                    More::Talk {
                        review_uid,
                        slice,
                        from,
                        cut,
                        mark,
                    } => self.talk(review_uid, slice, from, cut, Some(mark)),
                    More::Drafts {
                        review_uid,
                        before,
                        from,
                    } => self.past_drafts(review_uid, before, from),
                }
            }
            Intent::Talk { review_uid, slice } => {
                let from = match &slice {
                    Slice::Since(seen) => Given {
                        message: seen.message,
                        decision: seen.decision,
                    },
                    _ => Given::default(),
                };
                self.talk(review_uid, slice, from, None, None)
            }
            Intent::PastDrafts { review_uid } => self.past_drafts(review_uid, None, None),
            Intent::Stored(request) => match self.stored(request)? {
                Reply::Draft(draft) => Ok(receipt(draft)),
                Reply::Publication { receipt, notices } => Ok(json!({
                    "publication":receipt.id, "number":receipt.number, "round":receipt.round,
                    "notices":notices,
                })),
                Reply::DraftDiscarded => Ok(json!({"discarded":true})),
                Reply::Decision(decision) => Ok(json!({"decision":decision})),
                _ => Err(Failure::Unavailable),
            },
            Intent::Review {
                file: key,
                snapshot,
                action,
            } => {
                let (file, mut selection, presentation) = self.subject(&key, action.operation())?;
                let request = file.request(snapshot.as_deref(), action)?;
                // Only a new comment has a line for the store to check again.
                if let Selection::Recorded { file, .. } = &mut selection {
                    if !matches!(request, Request::Create { .. }) {
                        *file = None;
                    }
                }
                let replying = matches!(request, Request::ReplyDraft { .. });
                let ticket = self.ticket(presentation, request)?;
                let checkout = self.mount.checkout()?;
                self.mount.verify()?;
                let mut reply = Err(Failure::Unavailable);
                let file = Rc::new(file);
                let opened = Some(file.clone());
                self.service
                    .execute_git(ticket, checkout, selection, opened, |answer| reply = answer)?;
                let mut reply = reply?;
                if let Reply::Publication { notices, .. } = &mut reply {
                    let notices = std::mem::take(notices);
                    let mut answer = json!(file.answer(reply, &self.reader())?);
                    answer["notices"] = json!(notices);
                    return Ok(answer);
                }
                match reply {
                    Reply::Draft(draft) if replying => Ok(receipt(draft)),
                    reply => Ok(json!(file.answer(reply, &self.reader())?)),
                }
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
            lease.close();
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
            lease.close();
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
