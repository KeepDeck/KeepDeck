//! On real processes: `sh` scripts that start children of their own, read
//! back through files they write.

use super::*;
use std::fs;
use std::path::Path;

extern "C" {
    fn getpgid(pid: i32) -> i32;
}

/// A register of the test's own: the exit closes a register for good, and
/// the app's is shared by every test in this binary.
fn register() -> &'static Register {
    Box::leak(Box::new(Register::new()))
}

fn sh(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script);
    command
}

/// The pid a script wrote to `file`, once it has.
fn pid_in(file: &Path) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(pid) = fs::read_to_string(file)
            .ok()
            .and_then(|text| text.trim().parse().ok())
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "the script never wrote {}",
            file.display()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// Whether `pid` is gone, waiting up to a second for it to go: an orphan is
/// reaped by init, not by us, and not at once.
fn gone(pid: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        // SAFETY: signal 0 only asks whether the process exists.
        if unsafe { kill(pid, 0) } != 0 {
            return true;
        }
        if Instant::now() >= deadline {
            // SAFETY: a test's own leftover, killed so it does not outlive it.
            unsafe { kill(pid, 9) };
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// The helper's owner, as git's engine or a bounded run is: it reaps its
/// child once the child exits.
fn owned(helper: Helper) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut helper = helper;
        let _ = helper.wait();
    })
}

#[test]
fn a_helper_leads_a_process_group_of_its_own() {
    let mut helper = register().spawn(&mut sh("sleep 30")).unwrap();
    let pid = helper.id() as i32;
    // SAFETY: getpgid(2) on our own child.
    assert_eq!(unsafe { getpgid(pid) }, pid);
    helper.kill_tree();
    let _ = helper.wait();
}

#[test]
fn the_exit_stops_a_helper_with_the_children_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("child");
    let register = register();
    let helper = register
        .spawn(&mut sh(&format!(
            "sleep 30 & echo $! > '{}'; wait",
            file.display()
        )))
        .unwrap();
    let child = pid_in(&file);
    let owner = owned(helper);

    let started = Instant::now();
    register.stop_all(Duration::from_secs(5));

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "a helper that took TERM was waited out"
    );
    assert!(gone(child), "the helper's own child outlived the exit");
    owner.join().unwrap();
}

#[test]
fn the_exit_kills_a_helper_that_ignores_the_ask_once_the_grace_is_out() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("child");
    let register = register();
    // An ignored TERM is inherited: the child ignores it too.
    let helper = register
        .spawn(&mut sh(&format!(
            "trap '' TERM; sleep 30 & echo $! > '{}'; wait",
            file.display()
        )))
        .unwrap();
    let child = pid_in(&file);
    let owner = owned(helper);

    let started = Instant::now();
    register.stop_all(Duration::from_millis(200));

    assert!(
        started.elapsed() >= Duration::from_millis(200),
        "the grace was not given"
    );
    // Looked at before the owner is joined: the helper waits on its child.
    assert!(gone(child), "a child that ignored TERM outlived the exit");
    owner.join().unwrap();
}

#[test]
fn nothing_starts_once_the_exit_began() {
    let register = register();
    register.stop_all(Duration::from_millis(10));
    let refused = register
        .spawn(&mut sh("true"))
        .err()
        .expect("a spawn after the exit is refused");
    assert!(
        refused
            .get_ref()
            .is_some_and(|error| error.is::<Quitting>()),
        "{refused:?}"
    );
}

#[test]
fn a_helper_gives_its_place_up_when_dropped() {
    let register = register();
    let mut helper = register.spawn(&mut sh("true")).unwrap();
    let _ = helper.wait();
    assert_eq!(register.lock().running.len(), 1);
    drop(helper);
    assert!(register.lock().running.is_empty());
}

#[test]
fn a_helper_let_go_takes_what_it_left_in_its_group_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("child");
    let mut helper = register()
        .spawn(&mut sh(&format!(
            "sleep 30 >/dev/null 2>&1 & echo $! > '{}'",
            file.display()
        )))
        .unwrap();
    // The helper ends first, its child running on, streams its own.
    let _ = helper.wait();
    let child = pid_in(&file);

    drop(helper);

    assert!(gone(child), "what a helper left outlived it");
}

/// A script in `dir` that a helper leaves running: it sets `on_term` as its
/// TERM handler, then says its pid in `<script>.pid` — so a TERM after the
/// pid is read meets the handler — and waits to be stopped.
fn leftover(dir: &Path, on_term: &str) -> std::path::PathBuf {
    let script = dir.join("leftover");
    fs::write(
        &script,
        format!("trap '{on_term}' TERM\necho $$ > \"$0.pid\"\nwhile :; do sleep 0.05; done\n"),
    )
    .unwrap();
    script
}

#[test]
fn what_a_helper_let_go_left_is_asked_to_stop_before_it_is_killed() {
    let dir = tempfile::tempdir().unwrap();
    let script = leftover(dir.path(), r#"echo asked > "$0.asked"; exit 0"#);
    let mut helper = register()
        .spawn(&mut sh(&format!(
            "/bin/sh '{}' >/dev/null 2>&1 &",
            script.display()
        )))
        .unwrap();
    let _ = helper.wait();
    let child = pid_in(&dir.path().join("leftover.pid"));

    drop(helper);

    assert!(gone(child), "what a helper left outlived it");
    assert_eq!(
        fs::read_to_string(dir.path().join("leftover.asked"))
            .ok()
            .as_deref(),
        Some("asked\n"),
        "killed without being asked"
    );
}

/// A helper let go while the exit is under way leaves what it left to the
/// exit, with the exit's grace: its own shorter one would cut a child's
/// cleanup short.
#[test]
fn what_a_helper_let_go_during_the_exit_left_keeps_the_exit_s_grace() {
    let dir = tempfile::tempdir().unwrap();
    // Half a second of cleanup on the first TERM, deaf to the next.
    let script = leftover(
        dir.path(),
        r#"trap "" TERM; sleep 0.5; echo done > "$0.done"; exit 0"#,
    );
    let register = register();
    let helper = register
        .spawn(&mut sh(&format!(
            "/bin/sh '{}' >/dev/null 2>&1 & wait",
            script.display()
        )))
        .unwrap();
    let child = pid_in(&dir.path().join("leftover.pid"));
    // Reaps the helper as it ends on the exit's TERM, and lets it go.
    let owner = owned(helper);

    register.stop_all(Duration::from_secs(5));

    owner.join().unwrap();
    assert!(gone(child), "what the helper left outlived the exit");
    assert_eq!(
        fs::read_to_string(dir.path().join("leftover.done"))
            .ok()
            .as_deref(),
        Some("done\n"),
        "its cleanup was cut short"
    );
}

#[test]
fn kill_tree_reaches_the_children_a_helper_started() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("child");
    let mut helper = register()
        .spawn(&mut sh(&format!(
            "sleep 30 & echo $! > '{}'; wait",
            file.display()
        )))
        .unwrap();
    let child = pid_in(&file);

    assert!(helper.kill_tree());
    let _ = helper.wait();

    assert!(
        gone(child),
        "a kill of the helper alone left its child running"
    );
}

#[test]
fn a_bounded_wait_answers_an_exit_before_the_deadline() {
    let mut helper = register().spawn(&mut sh("exit 3")).unwrap();
    let status = helper
        .wait_until(Instant::now() + Duration::from_secs(5))
        .expect("an exiting helper is waited for");
    assert_eq!(status.code(), Some(3));
}

/// The wait gives up at the deadline, not before it, leaving the helper to
/// its owner, where a plain wait would stay as long as the helper runs.
#[test]
fn a_bounded_wait_gives_up_on_a_helper_still_running_at_the_deadline() {
    let mut helper = register().spawn(&mut sh("sleep 30")).unwrap();
    let started = Instant::now();
    let status = helper.wait_until(started + Duration::from_millis(100));
    let waited = started.elapsed();
    helper.kill_tree();
    let _ = helper.wait();
    assert_eq!(status, None, "a running helper has no exit to answer");
    assert!(
        waited >= Duration::from_millis(100),
        "the wait gave up before its deadline: {waited:?}"
    );
    assert!(
        waited < Duration::from_secs(5),
        "the wait outlived its deadline: {waited:?}"
    );
}
