//! The decision state of writing history records to the spill store and
//! accounting for their removal, for one terminal generation.
//!
//! The machine owns the write phase, the next attempt identity, the actual
//! records keyed by their full VT [`Reserve`], and the one coalesced
//! space-release fact deferred during an active write. It takes facts as
//! events and returns effects for the feeder to execute. A write attempt is
//! active until its I/O outcome arrives. A lack of room, a disk error or a
//! worker panic cancels the attempt's VT cell, preserving the source, and
//! pauses the phase, which keeps the reason ([`Stop`]) until it goes on; a new
//! readiness fact, confirmed space release, depth change or cleanup may start
//! at most one new attempt per event. A repeated failure pauses again without
//! another attempt, for its own reason. A pause for a full disk or a passing
//! failure is also ended by the program's output, once [`WRITE_RETRY`] is
//! over: with none coming nothing piles up, so nothing is tried. No timer
//! resumes a pause by itself. A closed generation is absorbing. A permanent
//! preparation refusal is executed through `Refuse` and the machine continues
//! with the next candidate.
//!
//! Removal is part of this machine, but its file commands remain feeder
//! effects. The last held fragment leaving or VT rejecting a successful write
//! starts exactly one removal; a record a copy has still to read is kept until
//! then. A record out of the history counts as leaving until its removal is
//! settled, so no more is dropped for room meanwhile. A confirmed removal
//! releases the record entry instead of keeping completed records. One that
//! failed is tried once more, after [`REMOVAL_RETRY`]; when that fails too, or
//! trying again is no use, the record is stuck: its file still takes its
//! space, nobody waits for it, and only a confirmation, however late, ends
//! that; it is asked for again only as another terminal frees room. A closed generation tries nothing again: its directory's closing
//! removes what is left.
//!
//! A read result's independent removal outcome is accounted once before any
//! frame decision; its confirmation is the same confirmation path as a remove
//! command result, and a confirmed read sends the one repeat command that
//! consumes the worker's confirmation marker. With the current single worker,
//! a remove command cannot run while a read hold exists, so `Deferred` cannot
//! be reached through that worker; the record state therefore has no separate
//! Deferred state. A Deferred outcome is neither a confirmation nor a failure:
//! the record stays removing until the read tells how its removal went.
//!
//! Space is reported released only by a confirmed removal, once per tracked
//! record, and coalesced into one deferred signal while a write is active. A
//! retryable failure consumes that signal once; success or closing clears it.
//!
//! The quota and the disk are shared, so another terminal's confirmed removal
//! may end a pause for want of room here too ([`Event::RoomFreed`]), and only
//! such a pause: the write is tried again first, for what it lacks now. It
//! says nothing of this terminal's own files. But if the quota still refuses,
//! those stuck are tried once more, once for that signal however many came
//! meanwhile: whatever kept them may have passed as well.
//!
//! History dropped for room on the disk ([`Event::MadeRoom`]) may give it
//! none: others may take it, or keep it for themselves. A later refusal that
//! lacks no less tells so, and dropping more is futile until a record is
//! written. The quota counts what is freed itself.

use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_vt::Reserve;

/// How long after removals failed they are tried again.
pub const REMOVAL_RETRY: Duration = Duration::from_secs(1);

/// How long after a failed write output does not have it tried again.
pub const WRITE_RETRY: Duration = Duration::from_secs(10);

/// One spill-write attempt minted by this machine. The feeder forms the VT
/// [`Reserve`] with this attempt's numeric id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttemptId(pub u64);

/// What the terminal's spill-write phase is waiting on now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No keep boundary is requested.
    Idle,
    /// A requested boundary waits for the run path's readiness fact.
    WaitingReady { keep: usize },
    /// A candidate waits for admission by the shared write budget.
    WaitingBudget { keep: usize },
    /// One spill job is out for this attempt.
    Active { keep: usize, attempt: AttemptId },
    /// Writing is paused, for the reason `stop` names; the source is
    /// preserved in VT and a new resume fact may try again: output too once
    /// it has `rested`.
    Paused {
        keep: usize,
        stop: Stop,
        rested: bool,
    },
    /// The generation is closed and no fact revives it.
    Closed,
}

/// Why writing is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The quota shared by every terminal lacked `missing` bytes to fit a
    /// record.
    Quota { missing: u64 },
    /// The disk had no room for a record: it lacked `missing` bytes of what
    /// the record takes with what is kept free, or, with none named, filled up
    /// as it was written.
    NoSpace { missing: Option<u64> },
    /// The record itself was refused: another try would do no better.
    Refused,
    /// Anything else: a disk error, free space that could not be read, or a
    /// worker panic. It may pass.
    Failed,
}

impl Stop {
    /// Whether output has the write tried again. Room under the quota is told
    /// of when it comes.
    fn retried(self) -> bool {
        match self {
            Stop::NoSpace { .. } | Stop::Failed => true,
            Stop::Quota { .. } | Stop::Refused => false,
        }
    }
}

/// The I/O failure facts a worker reports before the phase decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteFailure {
    /// The session generation's directory is closed.
    Closed,
    /// The directory was not open when the write was attempted.
    NotOpen,
    /// The record was not written, for this reason.
    Stopped(Stop),
}

impl WriteFailure {
    /// Why writing pauses, when it pauses for this.
    fn stop(self) -> Stop {
        match self {
            WriteFailure::Stopped(stop) => stop,
            WriteFailure::Closed | WriteFailure::NotOpen => Stop::Failed,
        }
    }
}

/// The removal result delivered by the worker for one full Reserve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalOutcome {
    /// The record's file and space are confirmed removed.
    Removed,
    /// A read still held the file; removal waits for that read's confirmation.
    Deferred,
    /// Nobody had asked for the removal: what most reads tell.
    NotRequested,
    /// The file could not be removed; another try may do it.
    Failed,
    /// Nothing was removed, and another try would do no better.
    Refused,
}

/// Facts that can change the spill-write phase, record accounting or space
/// release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A window policy asks for this keep depth, or changes it, with the
    /// current readiness fact. A changed depth also resumes a pause; the
    /// same depth never does.
    DepthChanged { keep: usize, ready: bool },
    /// A new readiness fact arrived for the run path.
    Ready,
    /// The write-budget wake for a waiting candidate arrived.
    BudgetWake,
    /// Taking a candidate found no job for this active attempt.
    NoJob { attempt: AttemptId },
    /// Taking a candidate received a waiting budget decision for this
    /// active attempt.
    BudgetWaiting { attempt: AttemptId },
    /// The worker wrote the record for this active attempt; VT must finish
    /// it with the receipt before the record and next attempt are decided.
    Written { attempt: AttemptId },
    /// VT finished the written record for this active attempt.
    Finished {
        attempt: AttemptId,
        reserve: Reserve,
        accepted: bool,
    },
    /// The worker permanently refused preparation for this active attempt;
    /// VT must refuse its block and the next candidate may be taken.
    Refused { attempt: AttemptId },
    /// The worker failed or panicked for this active attempt. `ready` is the
    /// readiness fact at the failure.
    Failed {
        attempt: AttemptId,
        failure: WriteFailure,
        ready: bool,
    },
    /// The window policy selected (`Some`) or cleared (`None`) the exact
    /// body it wants written, with the derived `keep` boundary and current
    /// run-path readiness. In this mode the owner re-decides on later facts;
    /// the machine never chooses another target or depth itself.
    WindowChoice {
        target: Option<u64>,
        keep: usize,
        ready: bool,
    },
    /// The generation or its worker stopped accepting work.
    Closed,
    /// Another terminal's files were confirmed off the disk.
    RoomFreed,
    /// History was dropped for the room the pause names.
    MadeRoom,
    /// A history cleanup/clear fact occurred.
    Cleaned,
    /// The last held fragment carrying this record left the history, and
    /// nothing else needs its file, or does any more.
    LastFragmentGone { reserve: Reserve },
    /// It left the history, but a copy has still to read the record: its
    /// file goes once [`LastFragmentGone`](Self::LastFragmentGone) is told.
    LastFragmentKept { reserve: Reserve },
    /// One remove command finished with this outcome for the full Reserve.
    RemovalResult {
        reserve: Reserve,
        outcome: RemovalOutcome,
    },
    /// One read result carried its independent removal outcome for the full
    /// Reserve; it is accounted once regardless of the read frame's fate.
    ReadRemoval {
        reserve: Reserve,
        outcome: RemovalOutcome,
    },
    /// The wait of this round of failed removals is over.
    RemovalRetry { round: u64 },
    /// The program's output came.
    Output,
    /// The pause lasted [`WRITE_RETRY`].
    Rested,
}

/// What the feeder executes after a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Take one candidate for this attempt id and keep depth, then report
    /// its admission outcome back as `NoJob`, `BudgetWaiting`, or leave the
    /// phase active once the worker accepts it.
    Take { attempt: AttemptId, keep: usize },
    /// Take exactly the body identity chosen by the window policy for this
    /// attempt id and derived keep depth.
    TakeTarget {
        attempt: AttemptId,
        keep: usize,
        target: u64,
    },
    /// Apply the receipt of the active successful write to VT.
    Finish { attempt: AttemptId },
    /// Apply the permanent refusal of the active write to VT.
    Refuse { attempt: AttemptId },
    /// Cancel the active VT spill job, preserving its source.
    Cancel { attempt: AttemptId },
    /// Remove any waiting write-budget request.
    Withdraw,
    /// Send one remove command for this tracked record: its removal, the one
    /// more try after it failed or after another terminal freed room, or the
    /// protocol repeat after a read confirmation.
    Remove { reserve: Reserve },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Record {
    /// VT holds the accepted record and its file exists.
    Stored,
    /// Out of the history, its file kept for a copy to read.
    Kept,
    /// One removal has been initiated and not yet confirmed.
    Removing,
    /// It failed, and is tried once more when the wait of `round` is over.
    Failed { round: u64 },
    /// Tried once more, not yet confirmed.
    Retrying,
    /// Not removed, and not tried again but after [`Event::RoomFreed`]: its
    /// file still takes its space.
    Stuck,
}

type Link = Option<Arc<Node>>;

/// One immutable AVL node. Path copying on insert/remove keeps untouched
/// subtrees shared between the old and new record registries.
#[derive(Clone, Debug)]
struct Node {
    key: Reserve,
    value: Record,
    height: u32,
    left: Link,
    right: Link,
}

/// The record registry as a persistent AVL tree keyed by the full Reserve.
///
/// Cloning shares the root in O(1); a one-record insert or removal copies
/// only its O(log R) path. A no-op returns the same root pointer, so the
/// owner event can detect real change without comparing the whole map.
#[derive(Clone, Debug, Default)]
struct Records {
    root: Link,
    len: usize,
}

impl Records {
    fn new() -> Self {
        Self::default()
    }

    fn same(&self, other: &Self) -> bool {
        self.len == other.len
            && match (&self.root, &other.root) {
                (None, None) => true,
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                _ => false,
            }
    }

    fn get(&self, key: &Reserve) -> Option<&Record> {
        let mut tree = &self.root;
        while let Some(node) = tree {
            match key.cmp(&node.key) {
                Ordering::Equal => return Some(&node.value),
                Ordering::Less => tree = &node.left,
                Ordering::Greater => tree = &node.right,
            }
        }
        None
    }

    fn insert(&mut self, key: Reserve, value: Record) -> Option<Record> {
        let (root, old, changed) = insert_tree(&self.root, key, value);
        if changed {
            self.root = root;
            if old.is_none() {
                self.len += 1;
            }
        }
        old
    }

    fn remove(&mut self, key: &Reserve) -> Option<Record> {
        let (root, old, changed) = remove_tree(&self.root, key);
        if changed {
            self.root = root;
            self.len -= 1;
        }
        old
    }

    fn entries(&self) -> Vec<(Reserve, Record)> {
        let mut entries = Vec::with_capacity(self.len);
        collect_entries(&self.root, &mut entries);
        entries
    }
}

impl PartialEq for Records {
    fn eq(&self, other: &Self) -> bool {
        if self.same(other) {
            return true;
        }
        self.len == other.len && self.entries() == other.entries()
    }
}

impl Eq for Records {}

fn collect_entries(tree: &Link, entries: &mut Vec<(Reserve, Record)>) {
    if let Some(node) = tree {
        collect_entries(&node.left, entries);
        entries.push((node.key, node.value));
        collect_entries(&node.right, entries);
    }
}

fn height(tree: &Link) -> u32 {
    tree.as_ref().map_or(0, |node| node.height)
}

fn make(key: Reserve, value: Record, left: Link, right: Link) -> Link {
    let height = height(&left).max(height(&right)).saturating_add(1);
    Some(Arc::new(Node {
        key,
        value,
        height,
        left,
        right,
    }))
}

fn balanced(key: Reserve, value: Record, left: Link, right: Link) -> Link {
    let left_height = height(&left);
    let right_height = height(&right);
    if left_height > right_height + 1 {
        let left_node = left.as_ref().expect("left subtree is taller than empty");
        if height(&left_node.left) >= height(&left_node.right) {
            let new_right = make(key, value, left_node.right.clone(), right);
            return make(
                left_node.key,
                left_node.value,
                left_node.left.clone(),
                new_right,
            );
        }
        let middle = left_node
            .right
            .as_ref()
            .expect("double right rotation needs a left-right child");
        let new_left = make(
            left_node.key,
            left_node.value,
            left_node.left.clone(),
            middle.left.clone(),
        );
        let new_right = make(key, value, middle.right.clone(), right);
        return make(middle.key, middle.value, new_left, new_right);
    }
    if right_height > left_height + 1 {
        let right_node = right
            .as_ref()
            .expect("right subtree is taller than empty");
        if height(&right_node.right) >= height(&right_node.left) {
            let new_left = make(key, value, left, right_node.left.clone());
            return make(
                right_node.key,
                right_node.value,
                new_left,
                right_node.right.clone(),
            );
        }
        let middle = right_node
            .left
            .as_ref()
            .expect("double left rotation needs a right-left child");
        let new_left = make(key, value, left, middle.left.clone());
        let new_right = make(
            right_node.key,
            right_node.value,
            middle.right.clone(),
            right_node.right.clone(),
        );
        return make(middle.key, middle.value, new_left, new_right);
    }
    make(key, value, left, right)
}

fn insert_tree(
    tree: &Link,
    key: Reserve,
    value: Record,
) -> (Link, Option<Record>, bool) {
    let Some(node) = tree else {
        return (make(key, value, None, None), None, true);
    };
    match key.cmp(&node.key) {
        Ordering::Equal => {
            let old = Some(node.value);
            if node.value == value {
                (Some(Arc::clone(node)), old, false)
            } else {
                (
                    make(key, value, node.left.clone(), node.right.clone()),
                    old,
                    true,
                )
            }
        }
        Ordering::Less => {
            let (left, old, changed) = insert_tree(&node.left, key, value);
            if !changed {
                (Some(Arc::clone(node)), old, false)
            } else {
                (
                    balanced(node.key, node.value, left, node.right.clone()),
                    old,
                    true,
                )
            }
        }
        Ordering::Greater => {
            let (right, old, changed) = insert_tree(&node.right, key, value);
            if !changed {
                (Some(Arc::clone(node)), old, false)
            } else {
                (
                    balanced(node.key, node.value, node.left.clone(), right),
                    old,
                    true,
                )
            }
        }
    }
}

fn remove_min(node: &Arc<Node>) -> (Reserve, Record, Link) {
    if let Some(left) = &node.left {
        let (key, value, new_left) = remove_min(left);
        (
            key,
            value,
            balanced(node.key, node.value, new_left, node.right.clone()),
        )
    } else {
        (node.key, node.value, node.right.clone())
    }
}

fn remove_tree(
    tree: &Link,
    key: &Reserve,
) -> (Link, Option<Record>, bool) {
    let Some(node) = tree else {
        return (None, None, false);
    };
    match key.cmp(&node.key) {
        Ordering::Equal => {
            let old = Some(node.value);
            let root = if node.left.is_none() {
                node.right.clone()
            } else if node.right.is_none() {
                node.left.clone()
            } else {
                let (next_key, next_value, new_right) = remove_min(
                    node.right
                        .as_ref()
                        .expect("both children exist for a successor"),
                );
                balanced(
                    next_key,
                    next_value,
                    node.left.clone(),
                    new_right,
                )
            };
            (root, old, true)
        }
        Ordering::Less => {
            let (left, old, changed) = remove_tree(&node.left, key);
            if !changed {
                (Some(Arc::clone(node)), old, false)
            } else {
                (
                    balanced(node.key, node.value, left, node.right.clone()),
                    old,
                    true,
                )
            }
        }
        Ordering::Greater => {
            let (right, old, changed) = remove_tree(&node.right, key);
            if !changed {
                (Some(Arc::clone(node)), old, false)
            } else {
                (
                    balanced(node.key, node.value, node.left.clone(), right),
                    old,
                    true,
                )
            }
        }
    }
}

/// One terminal generation's pure spill-write and record state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spilling {
    next_id: Option<u64>,
    phase: Phase,
    /// The actual stored or removing records, keyed by their full Reserve.
    records: Records,
    /// How many of them are out of the history, their removal not settled.
    leaving: usize,
    /// How many of them are out of the history, kept for a copy.
    kept: usize,
    /// How many of them are stuck.
    stuck: usize,
    /// The round of failed removals that waits, or waited last. One that
    /// fails while a round waits is of the next, so each waits its full time.
    round: u64,
    /// Whether that round still waits.
    retry_due: bool,
    /// At least one confirmed removal released space while a write attempt
    /// was active; coalesced until that attempt ends.
    space_released: bool,
    /// Another terminal freed room while records here were stuck: they are
    /// tried once more if the quota refuses the next write.
    unstick: bool,
    /// What the disk lacked when history was last dropped for room on it,
    /// until a record is written.
    made_room: Option<u64>,
    /// Whether window policy scheduling owns attempts instead of the
    /// legacy external keep-depth trigger.
    window: bool,
    /// The exact body identity selected by the window policy for the
    /// current waiting or active attempt.
    target: Option<u64>,
}

impl Default for Spilling {
    fn default() -> Self {
        Self::new()
    }
}

impl Spilling {
    pub fn new() -> Self {
        Self {
            next_id: Some(0),
            phase: Phase::Idle,
            records: Records::new(),
            leaving: 0,
            kept: 0,
            stuck: 0,
            round: 0,
            retry_due: false,
            space_released: false,
            unstick: false,
            made_room: None,
            window: false,
            target: None,
        }
    }

    /// The current phase, for observation by the owner and tests.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Whether a record that left the history is still to free its space on
    /// the disk: its removal is not settled, or waits for a copy.
    pub fn leaving(&self) -> bool {
        self.leaving > 0 || self.kept > 0
    }

    /// Whether all such records wait for a copy: none frees its space before
    /// the copy is over with it.
    pub fn kept(&self) -> bool {
        self.leaving == 0 && self.kept > 0
    }

    /// Whether dropping more history may free nothing: a record dropped
    /// before could not be removed, or the disk lacks no less than it did
    /// when history was last dropped for it.
    pub fn futile(&self) -> bool {
        let no_less = match (self.phase, self.made_room) {
            (
                Phase::Paused {
                    stop: Stop::NoSpace { missing: Some(now) },
                    ..
                },
                Some(before),
            ) => now >= before,
            _ => false,
        };
        self.stuck() || no_less
    }

    /// Whether a record that left the history keeps its space on the disk: it
    /// could not be removed, and is not tried again by itself.
    pub fn stuck(&self) -> bool {
        self.stuck > 0
    }

    /// Whether the owner's window policy drives this write path.
    pub fn is_window(&self) -> bool {
        self.window
    }

    /// The body identity chosen by the window policy for the current
    /// waiting or active attempt.
    pub fn target(&self) -> Option<u64> {
        self.target
    }

    /// `record` put at `reserve` — none takes it away — and counted; what was
    /// there.
    fn put(&mut self, reserve: Reserve, record: Option<Record>) -> Option<Record> {
        let old = match record {
            Some(record) => self.records.insert(reserve, record),
            None => self.records.remove(&reserve),
        };
        if let Some(count) = old.and_then(|old| self.count(old)) {
            *count -= 1;
        }
        if let Some(count) = record.and_then(|record| self.count(record)) {
            *count += 1;
        }
        old
    }

    /// The count `record` is in, if any.
    fn count(&mut self, record: Record) -> Option<&mut usize> {
        match record {
            Record::Stored => None,
            Record::Kept => Some(&mut self.kept),
            Record::Removing | Record::Failed { .. } | Record::Retrying => {
                Some(&mut self.leaving)
            }
            Record::Stuck => Some(&mut self.stuck),
        }
    }

    /// The next round of failed removals begins to wait.
    fn begin_round(&mut self) {
        self.round += 1;
        self.retry_due = true;
    }

    fn take_id(&mut self) -> Option<AttemptId> {
        let id = self.next_id?;
        self.next_id = id.checked_add(1);
        Some(AttemptId(id))
    }
}

/// The timers the state needs: the wait of the round of failed removals, and
/// a pause's before output may end it. Two pauses have a write between them,
/// so each has its own wait. A closed generation needs none.
pub fn work(state: &Spilling) -> Owed<Effect, Event> {
    let mut owed = Owed::nothing();
    if state.phase == Phase::Closed {
        return owed;
    }
    if state.retry_due {
        owed = owed.after(REMOVAL_RETRY, Event::RemovalRetry { round: state.round });
    }
    if let Phase::Paused {
        stop,
        rested: false,
        ..
    } = state.phase
    {
        if stop.retried() {
            owed = owed.after(WRITE_RETRY, Event::Rested);
        }
    }
    owed
}

/// Applies one fact to the spill state and returns the effects the feeder
/// must execute in order.
pub fn update(state: &Spilling, event: Event) -> Next<Spilling, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::DepthChanged { keep, ready } => {
            if !next.window {
                depth(&mut next, keep, ready, &mut effects);
            }
        }
        Event::Ready => {
            if next.window {
                if matches!(next.phase, Phase::WaitingReady { .. } | Phase::Paused { .. }) {
                    next.phase = Phase::Idle;
                    next.target = None;
                }
            } else if let Phase::WaitingReady { keep } | Phase::Paused { keep, .. } = next.phase {
                begin(&mut next, keep, true, &mut effects);
            }
        }
        Event::BudgetWake => {
            if !next.window {
                if let Phase::WaitingBudget { keep } = next.phase {
                    begin(&mut next, keep, true, &mut effects);
                }
            }
        }
        Event::WindowChoice {
            target,
            keep,
            ready,
        } => window_choice(&mut next, target, keep, ready, &mut effects),
        Event::NoJob { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::Idle;
                    next.space_released = false;
                    if next.window {
                        next.target = None;
                    }
                    effects.push(Effect::Withdraw);
                }
            }
        }
        Event::BudgetWaiting { attempt } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.phase = Phase::WaitingBudget { keep };
                    next.space_released = false;
                }
            }
        }
        Event::Written { attempt } => {
            if let Phase::Active {
                attempt: active, ..
            } = next.phase
            {
                if active == attempt {
                    effects.push(Effect::Finish { attempt });
                }
            }
        }
        Event::Finished {
            attempt,
            reserve,
            accepted,
        } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.space_released = false;
                    next.unstick = false;
                    next.made_room = None;
                    if accepted {
                        next.put(reserve, Some(Record::Stored));
                    } else if next.put(reserve, Some(Record::Removing)).is_none() {
                        effects.push(Effect::Remove { reserve });
                    }
                    if next.window {
                        next.phase = Phase::Idle;
                        next.target = None;
                    } else {
                        begin(&mut next, keep, true, &mut effects);
                    }
                }
            }
        }
        Event::Refused { attempt } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    next.space_released = false;
                    effects.push(Effect::Refuse { attempt });
                    if next.window {
                        next.phase = Phase::Idle;
                        next.target = None;
                    } else {
                        begin(&mut next, keep, true, &mut effects);
                    }
                }
            }
        }
        Event::Failed {
            attempt,
            failure,
            ready,
        } => {
            if let Phase::Active {
                keep,
                attempt: active,
            } = next.phase
            {
                if active == attempt {
                    effects.push(Effect::Cancel { attempt });
                    if next.window {
                        let released = std::mem::take(&mut next.space_released);
                        next.target = None;
                        match failure {
                            WriteFailure::Closed => {
                                next.space_released = false;
                                next.phase = Phase::Closed;
                            }
                            _ if released => {
                                next.phase = Phase::Idle;
                            }
                            _ => pause(&mut next, keep, failure.stop(), &mut effects),
                        }
                    } else {
                        match failure {
                            WriteFailure::Closed => {
                                next.space_released = false;
                                next.phase = Phase::Closed;
                            }
                            WriteFailure::NotOpen if !ready => {
                                next.space_released = false;
                                next.phase = Phase::WaitingReady { keep };
                            }
                            _ => {
                                if next.space_released {
                                    next.space_released = false;
                                    begin(&mut next, keep, true, &mut effects);
                                } else {
                                    pause(&mut next, keep, failure.stop(), &mut effects);
                                }
                            }
                        }
                    }
                }
            }
        }
        Event::Closed => {
            if matches!(next.phase, Phase::WaitingBudget { .. }) {
                effects.push(Effect::Withdraw);
            }
            next.space_released = false;
            next.phase = Phase::Closed;
            next.target = None;
        }
        Event::RoomFreed => room_freed(&mut next, &mut effects),
        Event::MadeRoom => {
            if let Phase::Paused {
                stop: Stop::NoSpace { missing },
                ..
            } = next.phase
            {
                next.made_room = missing;
            }
        }
        Event::Cleaned => resume(&mut next, &mut effects),
        Event::Output => {
            if matches!(next.phase, Phase::Paused { rested: true, .. }) {
                resume(&mut next, &mut effects);
            }
        }
        Event::Rested => {
            if let Phase::Paused { rested, .. } = &mut next.phase {
                *rested = true;
            }
        }
        Event::LastFragmentGone { reserve } => {
            if let Some(Record::Stored | Record::Kept) = next.records.get(&reserve) {
                next.put(reserve, Some(Record::Removing));
                effects.push(Effect::Remove { reserve });
            }
        }
        Event::LastFragmentKept { reserve } => {
            if next.records.get(&reserve) == Some(&Record::Stored) {
                next.put(reserve, Some(Record::Kept));
            }
        }
        Event::RemovalResult { reserve, outcome } => match outcome {
            RemovalOutcome::Removed => {
                confirm_removed(&mut next, reserve, false, &mut effects);
            }
            // With one serial worker no read hold overlaps a remove command,
            // so Deferred is not reachable here; if it is supplied anyway the
            // record simply stays as it is until that read's outcome arrives.
            RemovalOutcome::Deferred => {}
            RemovalOutcome::Failed => not_removed(&mut next, reserve, true),
            RemovalOutcome::NotRequested | RemovalOutcome::Refused => {
                not_removed(&mut next, reserve, false);
            }
        },
        Event::ReadRemoval { reserve, outcome } => match outcome {
            RemovalOutcome::Removed => {
                confirm_removed(&mut next, reserve, true, &mut effects);
            }
            // Another read holds the file, or the remove command is still to
            // come and tells how it went itself.
            RemovalOutcome::Deferred | RemovalOutcome::NotRequested => {}
            RemovalOutcome::Failed => not_removed(&mut next, reserve, true),
            RemovalOutcome::Refused => not_removed(&mut next, reserve, false),
        },
        Event::RemovalRetry { round } => {
            if next.retry_due && round == next.round && next.phase != Phase::Closed {
                retry_removals(&mut next, &mut effects);
            }
        }
    }
    let changed = next.next_id != state.next_id
        || next.phase != state.phase
        || next.space_released != state.space_released
        || next.unstick != state.unstick
        || next.made_room != state.made_room
        || next.window != state.window
        || next.target != state.target
        || next.round != state.round
        || next.retry_due != state.retry_due
        || !next.records.same(&state.records);
    let mut done = if changed { to(next) } else { stay() };
    for effect in effects {
        done = done.run(effect);
    }
    done
}

/// The one confirmation path for a remove-command result and a read result.
/// A duplicate or unknown Reserve has no tracked record and does nothing.
/// A read confirmation of a record asked to go sends the one protocol repeat;
/// both paths then report the released space once.
fn confirm_removed(
    next: &mut Spilling,
    reserve: Reserve,
    from_read: bool,
    effects: &mut Vec<Effect>,
) {
    let Some(record) = next.put(reserve, None) else {
        return;
    };
    if from_read && !matches!(record, Record::Stored | Record::Kept) {
        effects.push(Effect::Remove { reserve });
    }
    emit_space_released(next, effects);
}

/// The one path of a removal that did nothing: tried once more when `again`
/// may help and this was the first try, and stuck otherwise. No space is
/// released. A record with no try out is left as it is.
fn not_removed(next: &mut Spilling, reserve: Reserve, again: bool) {
    let first = match next.records.get(&reserve) {
        Some(Record::Removing) => true,
        Some(Record::Retrying) => false,
        _ => return,
    };
    if !(first && again) || next.phase == Phase::Closed {
        next.put(reserve, Some(Record::Stuck));
        return;
    }
    let round = if next.retry_due {
        next.round + 1
    } else {
        next.begin_round();
        next.round
    };
    next.put(reserve, Some(Record::Failed { round }));
}

/// The wait of the current round is over: its records are tried once more,
/// and the next round waits if any failed meanwhile.
fn retry_removals(next: &mut Spilling, effects: &mut Vec<Effect>) {
    next.retry_due = false;
    let mut later = false;
    for (reserve, record) in next.records.entries() {
        let Record::Failed { round } = record else {
            continue;
        };
        if round > next.round {
            later = true;
            continue;
        }
        next.put(reserve, Some(Record::Retrying));
        effects.push(Effect::Remove { reserve });
    }
    if later {
        next.begin_round();
    }
}

/// Writing pauses for `stop`. If that is the quota, and another terminal freed
/// room since records here got stuck, each of them is tried once more.
fn pause(next: &mut Spilling, keep: usize, stop: Stop, effects: &mut Vec<Effect>) {
    next.phase = Phase::Paused {
        keep,
        stop,
        rested: false,
    };
    if !matches!(stop, Stop::Quota { .. }) || !std::mem::take(&mut next.unstick) {
        return;
    }
    for (reserve, record) in next.records.entries() {
        if record == Record::Stuck {
            next.put(reserve, Some(Record::Retrying));
            effects.push(Effect::Remove { reserve });
        }
    }
}

/// Another terminal freed room: a pause for want of it ends, as a release of
/// this terminal's own would end it, and the stuck records may be tried again
/// if that is not enough. A pause for any other reason stays.
fn room_freed(next: &mut Spilling, effects: &mut Vec<Effect>) {
    if next.phase == Phase::Closed {
        return;
    }
    next.unstick = next.stuck();
    if let Phase::Paused {
        stop: Stop::Refused | Stop::Failed,
        ..
    } = next.phase
    {
        return;
    }
    emit_space_released(next, effects);
}

/// The only place a confirmed release reaches the write phase: a pause
/// consumes it immediately for one attempt, an active write defers one
/// coalesced signal until that attempt's outcome, and other phases ignore it.
fn emit_space_released(next: &mut Spilling, effects: &mut Vec<Effect>) {
    match next.phase {
        Phase::Paused { .. } => resume(next, effects),
        Phase::Active { .. } => next.space_released = true,
        _ => {}
    }
}

/// A pause ended: one new attempt, which the window policy chooses itself
/// when it drives the writing. Any other phase stays.
fn resume(next: &mut Spilling, effects: &mut Vec<Effect>) {
    let Phase::Paused { keep, .. } = next.phase else {
        return;
    };
    next.space_released = false;
    if next.window {
        next.phase = Phase::Idle;
        next.target = None;
    } else {
        begin(next, keep, true, effects);
    }
}

/// A depth request or change. The same depth never resumes a pause: only a
/// changed boundary or the other explicit resume facts do.
fn depth(next: &mut Spilling, keep: usize, ready: bool, effects: &mut Vec<Effect>) {
    match next.phase {
        Phase::Closed => {}
        Phase::Idle => begin(next, keep, ready, effects),
        Phase::WaitingReady { keep: old } => {
            if keep != old {
                next.phase = Phase::WaitingReady { keep };
            }
            if ready {
                begin(next, keep, true, effects);
            }
        }
        Phase::WaitingBudget { keep: old } => {
            if keep != old {
                if ready {
                    begin(next, keep, true, effects);
                } else {
                    next.phase = Phase::WaitingReady { keep };
                    effects.push(Effect::Withdraw);
                }
            }
        }
        Phase::Active {
            keep: old,
            attempt,
        } => {
            if keep != old {
                next.phase = Phase::Active { keep, attempt };
            }
        }
        Phase::Paused { keep: old, .. } => {
            if keep != old {
                begin(next, keep, ready, effects);
            }
        }
    }
}

/// Applies one owner window-policy choice. A selected target starts one
/// attempt for that exact identity and derived keep boundary; clearing it
/// withdraws any waiting request without disturbing an accepted write.
fn window_choice(
    next: &mut Spilling,
    target: Option<u64>,
    keep: usize,
    ready: bool,
    effects: &mut Vec<Effect>,
) {
    next.window = true;
    match target {
        Some(target) => {
            if matches!(next.phase, Phase::Closed | Phase::Active { .. }) {
                return;
            }
            if let Phase::WaitingBudget { keep: old } = next.phase {
                if old != keep || next.target != Some(target) {
                    effects.push(Effect::Withdraw);
                }
            }
            next.target = Some(target);
            if ready {
                begin_window(next, keep, target, effects);
            } else {
                next.phase = Phase::WaitingReady { keep };
            }
        }
        None => match next.phase {
            Phase::WaitingBudget { .. } => {
                effects.push(Effect::Withdraw);
                next.phase = Phase::Idle;
                next.space_released = false;
                next.target = None;
            }
            Phase::WaitingReady { .. } | Phase::Idle => {
                next.phase = Phase::Idle;
                next.target = None;
            }
            Phase::Paused { .. } => next.target = None,
            Phase::Active { .. } | Phase::Closed => {}
        },
    }
}

fn begin_window(
    next: &mut Spilling,
    keep: usize,
    target: u64,
    effects: &mut Vec<Effect>,
) {
    let Some(attempt) = next.take_id() else {
        next.phase = Phase::Closed;
        next.target = None;
        return;
    };
    next.phase = Phase::Active { keep, attempt };
    next.target = Some(target);
    effects.push(Effect::TakeTarget {
        attempt,
        keep,
        target,
    });
}

/// Begins one attempt when ready; a missing readiness fact waits, and an
/// exhausted attempt id closes the generation rather than looping.
fn begin(next: &mut Spilling, keep: usize, ready: bool, effects: &mut Vec<Effect>) {
    if !ready {
        next.phase = Phase::WaitingReady { keep };
        return;
    }
    let Some(attempt) = next.take_id() else {
        next.phase = Phase::Closed;
        return;
    };
    next.phase = Phase::Active { keep, attempt };
    effects.push(Effect::Take { attempt, keep });
}
