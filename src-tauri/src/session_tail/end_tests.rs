//! The end of a session's files, read once with nobody following them: how
//! the reading ended, and the rests on its way. That it says what an arming
//! tail says is in `claude_session_tests`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::reader::Ended;
use super::test_support::{temp_dir, USAGE_RECORD_LINE};
use super::{read_end, TailArming};

fn arming(path: &Path, siblings: &Path) -> TailArming {
    let usage = json!({ "match": [{ "key": "type", "equals": "usage.record" }], "keep": ["type", "usage"], "lane": "calls" });
    serde_json::from_value(json!({ "path": path, "agent": "kimi", "session": "s", "watches": [usage], "siblings": siblings })).unwrap()
}

/// How a reading of `wire.jsonl` in `dir` ends, and how many calls it gives.
fn read(dir: &Path) -> (Ended, usize) {
    let read = read_end(arming(&dir.join("wire.jsonl"), &dir.join("agents")), |_| {});
    (read.ended, read.reports.len())
}

fn may_be_read(path: &Path, may: bool) {
    let mode = match (may, path.is_dir()) {
        (false, _) => 0o000,
        (true, true) => 0o755,
        (true, false) => 0o644,
    };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn what_is_gone_is_told_from_what_cannot_be_read() {
    let dir = temp_dir();
    let (root, agents) = (dir.join("wire.jsonl"), dir.join("agents"));
    assert_eq!(read(&dir), (Ended::Gone, 0));
    fs::write(&root, format!("{USAGE_RECORD_LINE}\n")).unwrap();
    assert_eq!(read(&dir), (Ended::Whole, 1), "a folder that is not there holds nothing");

    let (one, nested) = (agents.join("one"), agents.join("one/nested"));
    fs::create_dir_all(&nested).unwrap();
    fs::write(one.join("wire.jsonl"), format!("{USAGE_RECORD_LINE}\n{USAGE_RECORD_LINE}\n")).unwrap();
    assert_eq!(read(&dir), (Ended::Whole, 3));
    for unreadable in [&nested, &one.join("wire.jsonl"), &agents, &root] {
        let calls = if *unreadable == nested { 3 } else if *unreadable == root { 2 } else { 1 };
        may_be_read(unreadable, false);
        let was = read(&dir);
        may_be_read(unreadable, true);
        assert_eq!(was, (Ended::Failed, calls), "{}", unreadable.display());
    }

    // It opens, and the first read of it fails.
    fs::remove_file(&root).unwrap();
    fs::create_dir(&root).unwrap();
    assert_eq!(read(&dir), (Ended::Failed, 2), "broken off");
    // The subagents' files outlived the session's own.
    fs::remove_dir(&root).unwrap();
    assert_eq!(read(&dir), (Ended::Gone, 2));
    fs::remove_dir_all(&dir).ok();
}

/// 20 MB a second at most, whether that is one file or many.
#[test]
fn a_reading_rests_by_all_it_has_read_and_says_the_same() {
    let dir = temp_dir();
    fs::create_dir(dir.join("agents")).unwrap();
    let filler = format!("{{\"type\":\"other\",\"text\":\"{}\"}}\n", "x".repeat(8000)).repeat(700);
    let files = [dir.join("wire.jsonl"), dir.join("agents/a.jsonl"), dir.join("agents/b.jsonl"), dir.join("agents/c.jsonl")];
    let mut bytes = 0;
    for file in &files {
        let text = format!("{filler}{USAGE_RECORD_LINE}\n");
        assert!(text.len() < 8 * 1024 * 1024, "none of them alone is worth a rest on the way");
        bytes += text.len();
        fs::write(file, text).unwrap();
    }
    let mut rests = Vec::new();
    let paced = read_end(arming(&files[0], &dir.join("agents")), |rest| rests.push(rest));
    let should = bytes as f64 / (20.0 * 1024.0 * 1024.0);
    assert!((rests.iter().sum::<Duration>().as_secs_f64() - should).abs() < 0.001, "{rests:?} of {should} s");
    assert_eq!(rests.len(), 3, "two on the way, and what is left at the end");
    assert_eq!(paced, read_end(arming(&files[0], &dir.join("agents")), |_| {}));
    assert_eq!((paced.ended, paced.reports.len()), (Ended::Whole, 4));
    fs::remove_dir_all(&dir).ok();
}
