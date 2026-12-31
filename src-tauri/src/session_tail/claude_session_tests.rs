//! A made-up claude session, from its files to its calls: the app's side.
//!
//! The files are followed by the declaration of claude's own plugin, and what
//! is passed on of them is exactly what `reads.json` says. The plugin's test
//! (`plugins/claude/src/usageTail.test.ts`) reads the same reports there and
//! makes calls of them, so neither side is tested against its own idea of the
//! other.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use keepdeck_usage::domain::repair::SessionFile;
use serde::Deserialize;
use serde_json::Value;

use super::dialects::{sibling_paths, TailWatch};
use super::reader::{Ended, TailCursor};
use super::route::{route, Routed};
use super::test_support::{set_mtime, temp_dir};
use super::{catch_up, read_end, spawn_tailer, usage_read_every_row, Asked, EndRead, Report, TailArming, TailPoller, TailState, Voice};

/// What claude's plugin declares for the session's file.
#[derive(Deserialize)]
struct Tail {
    path: String,
    siblings: String,
    watches: Vec<TailWatch>,
}

#[derive(Deserialize)]
struct Reads {
    reads: Vec<Read>,
}

/// One look at the files, as far as they are written by then.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    what: String,
    /// The files are followed from here on, by a tail of its own.
    follow: Option<Follow>,
    files: BTreeMap<String, Written>,
    passed_on: Vec<PassedOn>,
}

#[derive(Deserialize)]
struct Follow {
    since: Option<f64>,
}

#[derive(Deserialize)]
struct Written {
    lines: usize,
    /// The next line is there up to its middle.
    #[serde(default)]
    half: bool,
    /// Which of the shared files it is, if not the one of its own name.
    from: Option<String>,
    /// It takes the place of the file that was there.
    #[serde(default)]
    anew: bool,
    mtime: u64,
}

#[derive(Deserialize)]
struct PassedOn {
    report: Value,
}

fn shared(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/claude/conformance").join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Writes the file `name` of the session in `dir` as far as `written` says.
fn write(dir: &Path, name: &str, written: &Written) {
    let text = shared(&format!("session/{}", written.from.as_deref().unwrap_or(name)));
    let ends: Vec<usize> = text.match_indices('\n').map(|(at, _)| at + 1).collect();
    let whole = ends[written.lines - 1];
    let to = if written.half { whole.midpoint(ends[written.lines]) } else { whole };
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    if written.anew {
        let beside = path.with_extension("new");
        fs::write(&beside, &text[..to]).unwrap();
        fs::rename(&beside, &path).unwrap();
    } else {
        // The same file, longer than before.
        fs::write(&path, &text[..to]).unwrap();
    }
    set_mtime(&path, written.mtime);
}

/// The session's files, followed as a pane's are. A look at them holds
/// `state`, so whoever has it stands between two looks.
struct Followed {
    state: Arc<Mutex<TailState>>,
    said: mpsc::Receiver<Report>,
    _tail: TailPoller,
}

impl Followed {
    fn start(dir: &Path, declared: &Tail, since: Option<f64>) -> Followed {
        let state = arming(dir, declared, since).state("pane-1".into());
        let asked = Arc::new(Mutex::new(Asked { root: state.path.clone(), watches: state.watches.clone(), linked: Vec::new() }));
        let state = Arc::new(Mutex::new(state));
        let voice = Arc::new(Voice::default());
        let (tx, said) = mpsc::channel();
        let first = |state: &mut TailState, say: &dyn Fn(Report)| {
            catch_up(state, say);
        };
        spawn_tailer(Arc::clone(&state), Arc::clone(&voice), Arc::clone(&asked), Duration::from_millis(10), first, move |report| {
            let _ = tx.send(report);
        })
        .unwrap();
        Followed { state, said, _tail: TailPoller { voice, asked } }
    }

    /// All that was said until every file was read to its end.
    fn once_read(&self) -> Vec<Report> {
        let began = Instant::now();
        loop {
            {
                let state = self.state.lock().unwrap();
                if read_to_the_end(&state) {
                    return self.said.try_iter().collect();
                }
            }
            assert!(began.elapsed() < Duration::from_secs(10), "the files are not read to their end");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn read_to_the_end(state: &TailState) -> bool {
    let is_read = |path: &PathBuf, cursor: Option<&TailCursor>| cursor.is_some_and(|cursor| cursor.offset == fs::metadata(path).unwrap().len());
    is_read(&state.path, Some(&state.root))
        && state.siblings.iter().flat_map(|dir| sibling_paths(dir).0).all(|path| is_read(&path, state.subagents.get(&path)))
}

/// The report as the page is handed it, its file named from `dir` on.
fn as_handed_over(report: Report, dir: &Path) -> Value {
    let Routed::Report(report) = route(report) else { panic!("a call went another way than the numbers") };
    from_there(report.payload, dir)
}

fn from_there(mut payload: Value, dir: &Path) -> Value {
    let file = &mut payload["sourceRef"]["file"];
    *file = Path::new(file.as_str().unwrap()).strip_prefix(dir).unwrap().to_str().unwrap().into();
    payload
}

fn arming(dir: &Path, declared: &Tail, since: Option<f64>) -> TailArming {
    TailArming {
        path: dir.join(&declared.path).to_string_lossy().into_owned(),
        agent: "claude".into(),
        session: "made-up".into(),
        watches: declared.watches.clone(),
        siblings: Some(dir.join(&declared.siblings).to_string_lossy().into_owned()),
        since,
    }
}

#[test]
fn a_claude_session_is_passed_on_as_its_plugin_reads_it() {
    let declared: Tail = serde_json::from_str(&shared("tail.json")).unwrap();
    let Reads { reads } = serde_json::from_str(&shared("reads.json")).unwrap();
    let dir = temp_dir();
    let write_all = |read: &Read| read.files.iter().for_each(|(name, written)| write(&dir, name, written));

    let mut followed: Option<Followed> = None;
    for read in &reads {
        if let Some(follow) = &read.follow {
            drop(followed.take());
            write_all(read);
            followed = Some(Followed::start(&dir, &declared, follow.since));
        } else {
            let between_two_looks = followed.as_ref().expect("the first read follows").state.lock().unwrap();
            write_all(read);
            drop(between_two_looks);
        }
        let said = followed.as_ref().unwrap().once_read();
        let said: Vec<Value> = said.into_iter().map(|report| as_handed_over(report, &dir)).collect();
        let should: Vec<&Value> = read.passed_on.iter().map(|passed| &passed.report).collect();
        assert_eq!(said.iter().collect::<Vec<_>>(), should, "{}", read.what);
        // Nobody follows them, and what they hold is read once.
        if let Some(follow) = &read.follow {
            let EndRead { ended, reports } = read_end(arming(&dir, &declared, follow.since), |_| {});
            let reports: Vec<Value> = reports.into_iter().map(|report| from_there(report, &dir)).collect();
            assert_eq!((ended, reports.iter().collect::<Vec<_>>()), (Ended::Whole, should), "{}", read.what);
        }
    }

    drop(followed);
    fs::remove_dir_all(&dir).ok();
}

/// What the files of a session's totals say, by `proof/reads.json`.
#[derive(Deserialize)]
struct Proof {
    rows: BTreeMap<String, Value>,
    facts: Value,
}

/// Every file under `dir`: its bytes, and when it was last written.
fn as_they_stand(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let files = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
    files.map(|path| (path.clone(), (fs::read(&path).unwrap(), fs::metadata(&path).unwrap().modified().unwrap()))).collect()
}

/// The plugin's half is `plugins/claude/src/usageProof.test.ts`.
#[test]
fn every_row_a_sessions_totals_are_told_by_is_handed_over_and_nothing_is_written() {
    let watches: Vec<TailWatch> = serde_json::from_str(&shared("proof/watches.json")).unwrap();
    let Proof { rows, facts } = serde_json::from_str(&shared("proof/reads.json")).unwrap();
    let dir = temp_dir();
    for name in rows.keys() {
        fs::write(dir.join(name), shared(&format!("proof/{name}"))).unwrap();
    }
    let before = as_they_stand(&dir);
    for (name, rows) in rows {
        let read = usage_read_every_row(dir.join(&name).to_string_lossy().into(), watches.clone());
        assert_eq!(serde_json::to_value(read).unwrap(), rows, "{name}");
    }
    assert_eq!(usage_read_every_row(dir.join("gone.jsonl").to_string_lossy().into(), watches), []);
    assert_eq!(as_they_stand(&dir), before);
    let told: SessionFile = serde_json::from_value(serde_json::json!({ "rows": facts })).unwrap();
    assert_eq!(told.rows.len(), facts.as_array().unwrap().len(), "the ledger reads them");
    fs::remove_dir_all(&dir).ok();
}
