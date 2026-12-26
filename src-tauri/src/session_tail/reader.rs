//! Incremental byte reader for one followed file: offset + carried partial
//! line, fixed-size chunks, bounded buffering. Knows nothing about panes,
//! threads or Tauri — bytes in, dialect events out.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;

use serde::Serialize;

use super::dialects::{watched_events, Context, SourceRef, SourceTimestamp, TailWatch, TailedEvent};

#[derive(Default)]
pub(super) struct TailCursor {
    pub(super) offset: u64,
    pub(super) partial: Vec<u8>,
    /// Inside an abandoned oversized line — drop bytes until its newline.
    pub(super) skipping: bool,
    /// The latest `calls` context record read out of THIS file — what the
    /// calls after it ran on. Per file: a subagent's transcript names its
    /// own model, and a rewritten file starts over without one.
    pub(super) context: Context,
    /// (dev, ino) of the file last drained — a same-path REPLACEMENT (the
    /// CLI rewrote the transcript via rename) changes it even when the new
    /// file is longer than the old offset, which the shrink test alone
    /// reads as plain appends and then delivers history as live.
    identity: Option<(u64, u64)>,
}

#[cfg(unix)]
fn file_identity(metadata: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn file_identity(_metadata: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// A pathological line (megabytes with no newline yet) must not buffer
/// forever — past this cap the line is abandoned and the tail resyncs at
/// the next newline. Generous: real usage lines are a few KB.
const MAX_PARTIAL_BYTES: usize = 8 * 1024 * 1024;

/// How a read came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Ended {
    /// All there is was read.
    Whole,
    /// There is no such file.
    Gone,
    /// It could not be read, or not to its end.
    Failed,
}

impl Ended {
    /// Of a file or a folder that could not be opened.
    pub(super) fn by(error: &std::io::Error) -> Ended {
        match error.kind() {
            std::io::ErrorKind::NotFound => Ended::Gone,
            _ => Ended::Failed,
        }
    }
}

/// What one read of a file gives.
pub(super) struct FileRead {
    pub(super) events: Vec<TailedEvent>,
    /// The file was truncated or replaced, so all of it was read again.
    pub(super) rotated: bool,
    pub(super) ended: Ended,
}

impl FileRead {
    fn nothing(rotated: bool, ended: Ended) -> FileRead {
        FileRead { events: Vec::new(), rotated, ended }
    }
}

/// How much is read before a rest, and how much a second the rests let
/// through. macOS wakes a program in the background late, by about as much
/// after a long rest as after a short one: many short rests would slow the
/// reading to a fraction of that.
const UNRESTED_BYTES: u64 = 8 * 1024 * 1024;
const BYTES_A_SECOND: u64 = 20 * 1024 * 1024;

/// A reading nobody waits for rests on its way, so that a file of hundreds of
/// megabytes leaves the disk to others. It counts across the files it reads.
pub(super) struct Pace<S: FnMut(Duration)> {
    sleep: S,
    unrested: u64,
}

impl<S: FnMut(Duration)> Pace<S> {
    pub(super) fn new(sleep: S) -> Pace<S> {
        Pace { sleep, unrested: 0 }
    }

    pub(super) fn has_read(&mut self, bytes: usize) {
        self.unrested += bytes as u64;
        if self.unrested >= UNRESTED_BYTES {
            self.rest();
        }
    }

    /// For what was read since the last one: also at the end, or many small
    /// readings one after the other would have none.
    pub(super) fn rest(&mut self) {
        (self.sleep)(Duration::from_secs_f64(self.unrested as f64 / BYTES_A_SECOND as f64));
        self.unrested = 0;
    }
}

/// Read appended bytes in fixed-size chunks, returning events from complete
/// lines while carrying at most one bounded partial line. No prefix is ever
/// drained from a Vec, so catch-up remains linear even for large transcripts.
/// `has_read` hears of every chunk, and may rest there.
///
/// `watches` is the dialect's own declaration of which records to carry out
/// of the store. An empty watch list carries nothing: there are no arms of
/// our own left to fall back on.
///
/// `root` says whether this file IS the session or merely contributes to it
/// (a claude subagent transcript): a carried record's `root` mark.
pub(super) fn drain_file(
    path: &std::path::Path,
    cursor: &mut TailCursor,
    watches: &[TailWatch],
    root: bool,
    has_read: &mut dyn FnMut(usize),
) -> FileRead {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(error) => return FileRead::nothing(false, Ended::by(&error)),
    };
    // A transient stat failure must not TOUCH the cursor: `len` defaulting
    // to 0 would fake a shrink, reset the offset, and the next successful
    // poll would re-read the whole file as LIVE appends (the rotated flag
    // having been consumed by this tick's empty batch) — history delivered
    // as fresh events, the exact corruption rotation detection exists to
    // stop. Skip the tick; the next one resumes from the same offset.
    let Ok(metadata) = file.metadata() else {
        return FileRead::nothing(false, Ended::Failed);
    };
    let len = metadata.len();
    let file_mtime_ms = metadata
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64);
    // Rotation = the file shrank OR it is a different file at the same
    // path (dev/ino changed under an unchanged-or-longer length).
    let identity = file_identity(&metadata);
    let replaced = matches!((cursor.identity, identity), (Some(a), Some(b)) if a != b);
    let rotated = replaced || len < cursor.offset;
    if rotated {
        cursor.offset = 0;
        cursor.partial.clear();
        cursor.skipping = false;
        // A rewritten file has said nothing yet about what its calls run on.
        cursor.context = Context::default();
    }
    if identity.is_some() {
        cursor.identity = identity;
    }
    if len == cursor.offset {
        return FileRead::nothing(rotated, Ended::Whole);
    }
    if file.seek(SeekFrom::Start(cursor.offset)).is_err() {
        return FileRead::nothing(rotated, Ended::Failed);
    }

    let mut drained = Drained::default();
    let mut chunk = [0_u8; 64 * 1024];
    let ended = loop {
        match file.read(&mut chunk) {
            // A signal-interrupted read is not EOF: treating it as one
            // would end this drain mid-file and deliver the remainder next
            // poll as if it were fresh appends.
            Err(ref error) if error.kind() == std::io::ErrorKind::Interrupted => {
                continue;
            }
            Err(_) => break Ended::Failed,
            Ok(0) => break Ended::Whole,
            Ok(read) => {
                let base = cursor.offset;
                cursor.offset += read as u64;
                parse_chunk(
                    cursor,
                    &chunk[..read],
                    base,
                    watches,
                    Provenance {
                        file_mtime_ms,
                        root,
                        file: path.to_string_lossy().as_ref(),
                    },
                    &mut drained,
                );
                has_read(read);
            }
        }
    };
    FileRead { events: drained.events, rotated, ended }
}

/// What the lines of a file give, one after the other.
#[derive(Default)]
struct Drained {
    events: Vec<TailedEvent>,
    /// Which of them are calls that state no time and wait for the context
    /// record after them: it tells by when they were written.
    undated: Vec<usize>,
}

/// What this FILE lends every record read out of it: its mtime, as the
/// fallback for a record that stamps no time of its own, whether it is the
/// session's own file or a contributor to it, and its path — a call's place.
#[derive(Clone, Copy)]
struct Provenance<'a> {
    file_mtime_ms: Option<u64>,
    root: bool,
    file: &'a str,
}

/// One chunk, read from byte `base` of the file.
fn parse_chunk(
    cursor: &mut TailCursor,
    chunk: &[u8],
    base: u64,
    watches: &[TailWatch],
    from: Provenance<'_>,
    drained: &mut Drained,
) {
    let mut start = 0;
    if cursor.skipping {
        let Some(nl) = chunk.iter().position(|byte| *byte == b'\n') else {
            return;
        };
        cursor.skipping = false;
        start = nl + 1;
    }

    let mut context = std::mem::take(&mut cursor.context);
    while let Some(relative_nl) = chunk[start..].iter().position(|byte| *byte == b'\n') {
        let nl = start + relative_nl;
        let fragment = &chunk[start..nl];
        // Where the line began: in this chunk, or — for a line carried over
        // from earlier chunks — as far back as the part already held.
        let line_at = (base + start as u64).saturating_sub(cursor.partial.len() as u64);
        if cursor.partial.len() + fragment.len() <= MAX_PARTIAL_BYTES {
            if cursor.partial.is_empty() {
                push_event(watches, &mut context, fragment, from, line_at, drained);
            } else {
                cursor.partial.extend_from_slice(fragment);
                push_event(watches, &mut context, &cursor.partial, from, line_at, drained);
                cursor.partial.clear();
            }
        } else {
            cursor.partial.clear();
        }
        start = nl + 1;
    }
    cursor.context = context;

    let remainder = &chunk[start..];
    if cursor.partial.len() + remainder.len() > MAX_PARTIAL_BYTES {
        cursor.partial.clear();
        cursor.skipping = true;
    } else {
        cursor.partial.extend_from_slice(remainder);
    }
}

fn push_event(
    watches: &[TailWatch],
    context: &mut Context,
    line: &[u8],
    from: Provenance<'_>,
    line_at: u64,
    drained: &mut Drained,
) {
    // The dialect's watches are the whole of it now. This used to run them
    // alongside a set of arms of our own, and a line satisfying both
    // travelled twice — once as this side's reading of the numbers, once as
    // the record the other side reads for itself. There is only the second.
    for mut event in watched_events(line, watches, context) {
        event.source_mtime_ms = from.file_mtime_ms;
        if event.source_at.is_none() {
            if event.is_call() {
                drained.undated.push(drained.events.len());
            }
            event.source_at = from.file_mtime_ms.map(SourceTimestamp::UnixMillis);
        }
        // Stamped by the FILE, not by the record: a subagent's abort is the
        // subagent's own story, and no field of the record it was read from
        // could say which transcript it came out of.
        event.root = from.root;
        event.source_ref = Some(SourceRef {
            file: from.file.to_string(),
            offset: line_at,
        });
        drained.events.push(event);
    }
    if let (true, Some(next)) = (context.just_read, &context.latest) {
        for undated in drained.undated.drain(..) {
            drained.events[undated].payload["next"] = next.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    use super::super::dialects::{RecordMatch, TailLane};
    use super::super::test_support::*;
    use super::*;

    /// These tests are about BYTES — torn lines, oversized lines, a file
    /// swapped underneath the cursor — so the watch is the least specific one
    /// that can exist: carry anything with a `type`, keep that and nothing
    /// else. What the records mean is another module's test.
    fn any_typed_record() -> Vec<TailWatch> {
        vec![TailWatch {
            clauses: vec![RecordMatch {
                key: "type".into(),
                equals: None,
            }],
            keep: vec!["type".into()],
            lane: TailLane::Usage,
            replay_context: false,
            context: false,
            name: None,
            links: false,
        }]
    }

    fn drain(path: &std::path::Path, cursor: &mut TailCursor) -> Vec<TailedEvent> {
        drain_file(path, cursor, &any_typed_record(), true, &mut |_| {}).events
    }

    // A call's place in its store is the byte its line starts at — also for
    // a line torn across two reads.
    #[test]
    fn every_record_knows_the_byte_its_line_starts_at() {
        let dir = temp_dir();
        let path = dir.join("wire.jsonl");
        let first = format!("{TURN_CONTEXT_LINE}\n");
        let (head, rest) = TOKEN_COUNT_LINE.split_at(40);
        fs::write(&path, format!("{first}{head}")).unwrap();
        let mut cursor = TailCursor::default();
        let events = drain(&path, &mut cursor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].source_ref.as_ref().map(|r| r.offset), Some(0));
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{rest}").unwrap();
        let events = drain(&path, &mut cursor);
        assert_eq!(events[0].source_ref.as_ref().map(|r| r.offset), Some(first.len() as u64));
        assert_eq!(
            events[0].source_ref.as_ref().map(|r| r.file.clone()),
            Some(path.to_string_lossy().into_owned())
        );
        fs::remove_dir_all(&dir).ok();
    }

    /// Rows that state a time and are no call qualify the calls, which state
    /// none or their own.
    fn dated_rows_and_calls() -> Vec<TailWatch> {
        serde_json::from_value(serde_json::json!([
            { "match": [{ "key": "type", "equals": "call" }], "keep": ["id"], "lane": "calls" },
            { "match": [{ "key": "timestamp" }], "keep": ["timestamp"], "lane": "calls", "context": true }
        ]))
        .unwrap()
    }

    /// The first row behind it tells by when a record without a time was
    /// written. One read later is too late: the record is on its way.
    #[test]
    fn a_call_that_states_no_time_gets_the_context_record_after_it() {
        let dir = temp_dir();
        let path = dir.join("session.jsonl");
        let dated = |at: &str| format!("{{\"type\":\"note\",\"timestamp\":\"{at}\"}}\n");
        let call = |id: &str| format!("{{\"type\":\"call\",\"id\":\"{id}\"}}\n");
        let own = "{\"type\":\"call\",\"id\":\"own\",\"timestamp\":\"t2\"}\n";
        // More than is read at once.
        let between = format!("{{\"type\":\"other\",\"text\":\"{}\"}}\n", "x".repeat(100 * 1024));
        let rows = [&dated("t1"), &call("a"), &call("b"), own, &between, &dated("t3"), &dated("t4"), &call("last")].concat();
        fs::write(&path, rows).unwrap();
        let (mut cursor, watches) = (TailCursor::default(), dated_rows_and_calls());
        let told = |events: Vec<TailedEvent>| -> Vec<_> {
            let of = |payload: &serde_json::Value, side: &str| payload[side]["timestamp"].as_str().map(str::to_string);
            events.iter().map(|event| (event.payload["record"]["id"].as_str().unwrap().to_string(), of(&event.payload, "context"), of(&event.payload, "next"))).collect()
        };
        let row = |id: &str, context: &str, next: Option<&str>| (id.to_string(), Some(context.to_string()), next.map(str::to_string));
        let read = told(drain_file(&path, &mut cursor, &watches, true, &mut |_| {}).events);
        assert_eq!(read, [row("a", "t1", Some("t3")), row("b", "t1", Some("t3")), row("own", "t1", None), row("last", "t4", None)]);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{}{}{}", dated("t5"), call("c"), dated("t6")).unwrap();
        assert_eq!(told(drain_file(&path, &mut cursor, &watches, true, &mut |_| {}).events), [row("c", "t5", Some("t6"))]);
        fs::remove_dir_all(&dir).ok();
    }

    /// A row that says how the session was started is one with a date as well.
    #[test]
    fn a_named_context_is_attached_beside_the_other_one() {
        let dir = temp_dir();
        let path = dir.join("session.jsonl");
        let started = serde_json::json!({
            "match": [{ "key": "started" }], "keep": ["timestamp", "started"], "lane": "calls", "context": true, "name": "start"
        });
        // Told behind the watch that takes the same row, and before it.
        for position in [2, 0] {
            let mut watches = dated_rows_and_calls();
            watches.insert(position, serde_json::from_value(started.clone()).unwrap());
            let rows = [
                "{\"type\":\"call\",\"id\":\"a\"}",
                "{\"started\":\"new\",\"timestamp\":\"t1\"}",
                "{\"timestamp\":\"t2\"}",
                "{\"type\":\"call\",\"id\":\"b\"}",
                "{\"started\":\"again\",\"timestamp\":\"t3\"}",
                "{\"type\":\"call\",\"id\":\"c\"}",
                "",
            ];
            fs::write(&path, rows.join("\n")).unwrap();
            let mut cursor = TailCursor::default();
            let events = drain_file(&path, &mut cursor, &watches, true, &mut |_| {}).events;
            let sides: Vec<_> = events.iter().map(|event| (event.payload.get("context"), event.payload.get("next"))).collect();
            let row = |at: &str, start: &str, on: &str| serde_json::json!({ "timestamp": at, "start": { "timestamp": on, "started": start } });
            let dated = |at: &str| serde_json::json!({ "timestamp": at });
            assert_eq!(sides, [(None, Some(&dated("t1"))), (Some(&row("t2", "new", "t1")), Some(&dated("t3"))), (Some(&row("t3", "again", "t3")), None)]);
            // Read on from there it is still held, and read again it is found
            // in the file.
            let mut file = OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(file, "{{\"type\":\"call\",\"id\":\"d\"}}").unwrap();
            let next = drain_file(&path, &mut cursor, &watches, true, &mut |_| {}).events;
            let again = drain_file(&path, &mut TailCursor::default(), &watches, true, &mut |_| {}).events;
            assert_eq!((next.len(), &next[0].payload["context"]), (1, &row("t3", "again", "t3")));
            assert_eq!(again.last().unwrap().payload["context"], next[0].payload["context"]);
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn drain_reads_incrementally_and_carries_torn_lines() {
        let dir = temp_dir();
        let path = dir.join("rollout.jsonl");
        let mut cursor = TailCursor::default();

        // Nothing yet — the file doesn't even exist.
        assert!(drain(&path, &mut cursor).is_empty());

        // A torn write: half a line, no newline — nothing to parse, carried.
        let (head, rest) = TOKEN_COUNT_LINE.split_at(50);
        fs::write(&path, head).unwrap();
        assert!(drain(&path, &mut cursor).is_empty());

        // The rest lands (plus a full second line): both parse now.
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "{rest}\n{TURN_CONTEXT_LINE}\n").unwrap();
        drop(file);
        let events = drain(&path, &mut cursor);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].payload["record"]["type"], "event_msg");
        assert_eq!(events[1].payload["record"]["type"], "turn_context");

        // Already consumed — nothing new.
        assert!(drain(&path, &mut cursor).is_empty());

        // A shrunk file (rotation) restarts from zero instead of misreading.
        fs::write(&path, format!("{TURN_CONTEXT_LINE}\n")).unwrap();
        let events = drain(&path, &mut cursor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].payload["record"]["type"], "turn_context");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_oversized_line_is_abandoned_and_the_tail_resyncs() {
        let dir = temp_dir();
        let path = dir.join("wire.jsonl");
        let mut cursor = TailCursor::default();

        // A monster line spilling past the cap, no newline yet.
        fs::write(&path, vec![b'x'; MAX_PARTIAL_BYTES + 64]).unwrap();
        assert!(drain(&path, &mut cursor).is_empty());
        assert!(cursor.skipping, "the line is abandoned, not buffered");
        assert!(cursor.partial.is_empty());

        // Its newline finally lands, followed by a healthy line — the tail
        // resyncs and parses only the healthy one.
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        write!(file, "tail-of-monster\n{TURN_CONTEXT_LINE}\n").unwrap();
        drop(file);
        let events = drain(&path, &mut cursor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].payload["record"]["type"], "turn_context");
        assert!(!cursor.skipping);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_rotation_while_skipping_keeps_the_new_files_first_line() {
        let dir = temp_dir();
        let path = dir.join("wire.jsonl");
        let mut cursor = TailCursor::default();

        // Monster line puts the tail into skip mode…
        fs::write(&path, vec![b'x'; MAX_PARTIAL_BYTES + 64]).unwrap();
        assert!(drain(&path, &mut cursor).is_empty());
        assert!(cursor.skipping);

        // …then the file is ROTATED before the monster's newline arrives.
        // The fresh file's first line must parse, not vanish as the
        // monster's imagined tail.
        fs::write(&path, format!("{TURN_CONTEXT_LINE}\n")).unwrap();
        let events = drain(&path, &mut cursor);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].payload["record"]["type"], "turn_context");
        assert!(!cursor.skipping);

        fs::remove_dir_all(&dir).ok();
    }

    // Rotation must also catch a rename-replacement whose new file is at
    // least as long as the old offset — the shrink test alone reads its
    // tail as appends and delivers history as live.
    #[test]
    fn a_same_path_replacement_rotates_even_when_longer() {
        let dir = temp_dir();
        let path = dir.join("rollout-swap.jsonl");
        let mut cursor = TailCursor::default();
        fs::write(&path, format!("{TURN_CONTEXT_LINE}\n")).unwrap();
        let watches = any_typed_record();
        let FileRead { events, rotated, .. } = drain_file(&path, &mut cursor, &watches, true, &mut |_| {});
        assert_eq!(events.len(), 1);
        assert!(!rotated);

        let staged = dir.join("rollout-swap.jsonl.staged");
        fs::write(
            &staged,
            format!("{TURN_CONTEXT_LINE}\n{TOKEN_COUNT_LINE}\n{TURN_CONTEXT_LINE}\n"),
        )
        .unwrap();
        fs::rename(&staged, &path).unwrap();
        let FileRead { events, rotated, .. } = drain_file(&path, &mut cursor, &watches, true, &mut |_| {});
        assert_eq!(events.len(), 3, "the whole new file re-reads from zero");
        assert!(rotated, "a different inode at the same path is a rotation");
        fs::remove_dir_all(&dir).ok();
    }
}
