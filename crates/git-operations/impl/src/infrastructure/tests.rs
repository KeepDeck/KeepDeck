use super::*;
use std::io::{Seek, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

#[test]
fn a_stream_loss_overtakes_a_queued_change_only_once() {
    let gate = Gate::default();
    for lost in [false, true] {
        assert_eq!((0..500).filter(|_| gate.accept(lost)).count(), 1);
    }
    gate.queued.store(false, Ordering::Release);
    assert!(!gate.accept(false));
    assert!(!gate.accept(true));
}

pub(super) fn git(dir: &Path, args: &[&str], input: &[u8]) -> String {
    let mut stdin = tempfile::tempfile().unwrap();
    stdin.write_all(input).unwrap();
    stdin.rewind().unwrap();
    let output = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .stdin(stdin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn interrupt<W>(home: &Path, probe: &str, walk: W, read: impl FnOnce() -> Reply + Send) {
    let arm = home.join("arm");
    let ready = home.join("blocked");
    fs::write(&arm, probe).unwrap();
    thread::scope(|scope| {
        let job = scope.spawn(read);
        let limit = Duration::from_secs(5);
        let start = Instant::now();
        while !ready.exists() && !job.is_finished() && start.elapsed() < limit {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(ready.exists(), "rev-parse did not reach the blocking probe");
        let stopped = Instant::now();
        drop(walk);
        assert_eq!(job.join().unwrap(), Err(GitFailure::Stale));
        assert!(stopped.elapsed() < limit);
    });
    fs::remove_file(arm).unwrap();
    fs::remove_file(ready).unwrap();
}

#[test]
fn dropping_a_walk_interrupts_checkout_verification() {
    const CHILD: &str = "KEEPDECK_TEST_VERIFY";
    if let Some(home) = env::var_os(CHILD) {
        let home = Path::new(&home);
        for (name, probe) in [("repo", "before"), ("new\nline", "after")] {
            let dir = home.join(name);
            fs::create_dir(&dir).unwrap();
            git(&dir, &["init", "-q"], b"");
            let tree = git(&dir, &["mktree"], b"");
            let commit = git(&dir, &["commit-tree", &tree], b"empty");
            git(&dir, &["update-ref", "HEAD", &commit], b"");
            let pin = Pin::default();
            pin.checkout.set(Checkout::open(&dir).unwrap()).unwrap();
            snapshot::read(&pin, None, "scope".into(), true, None).unwrap();
            let tips = pin.prepared.lock().unwrap().clone().unwrap();
            let read = |reader: Reader| reader.read(&pin, &tips, "scope".into());

            if probe == "before" {
                let pending = comparison::Pending::default();
                let cancelled = pending.0.clone();
                interrupt(home, probe, pending, || read_requirements(&pin, &cancelled));
            }

            let directory = GitTreeDirectory {
                commit: commit.clone(),
                path: GitName::Text(String::new()),
            };
            let walk = tree::Walk::default();
            let listing = Reader::Tree(walk.reader(), directory.clone());
            interrupt(home, probe, walk, || read(listing));
            let fresh = tree::Walk::default();
            let result = read(Reader::Tree(fresh.reader(), directory)).unwrap();
            assert!(matches!(result, Observed::Tree(page) if page.tree == tree));

            let query = (probe == "after").then(|| GitSearch::Message {
                text: "empty".into(),
            });
            let walk = graph::Walk::default();
            let page = Reader::History {
                shared: walk.shared.clone(),
                query: query.clone(),
                record: None,
            };
            interrupt(home, probe, walk, || read(page));
            let fresh = graph::Walk::default();
            let result = read(Reader::History {
                shared: fresh.shared.clone(),
                query,
                record: None,
            })
            .unwrap();
            assert!(matches!(result, Observed::Page(page) if page.rows[0].oid == commit));
        }
        return;
    }

    // Keep the Git wrapper private to a child test process. Block the first
    // probe, then the last newline fallback after ls-tree or log has run.
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let script = home.join("git");
    fs::write(
        &script,
        r#"#!/bin/sh
set -e
if [ -f "$HOME/arm" ]; then
    read_mode=$(cat "$HOME/arm")
    case "$read_mode $*" in
        "after "*' ls-tree '*|"after "*' log '*) echo fallback > "$HOME/arm" ;;
        "before "*' rev-parse --path-format=absolute --is-inside-work-tree '*|\
        "fallback "*' rev-parse --path-format=absolute --git-common-dir')
            : > "$HOME/blocked"
            exec sleep 10 ;;
    esac
fi
PATH="${PATH#*:}" exec git "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let path = env::var_os("PATH").unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "infrastructure::tests::dropping_a_walk_interrupts_checkout_verification",
        ])
        .env_clear()
        .env(CHILD, home)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "PATH",
            env::join_paths(std::iter::once(home.to_owned()).chain(env::split_paths(&path)))
                .unwrap(),
        )
        .status()
        .unwrap();
    assert!(status.success());
    assert!(home.join("new\nline").is_dir());
}
