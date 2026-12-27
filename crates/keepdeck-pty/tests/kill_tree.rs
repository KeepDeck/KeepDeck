//! Kill must take the whole process tree, not just the direct child — a run
//! command's `&`-backgrounded process outliving its pane is a leak. Real PTYs
//! and real processes: these tests exercise the group-signal path end to end.

#![cfg(unix)]

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use keepdeck_pty::{PtySession, PtySpec, StopSignal, TermSize};

mod support;
use support::{read, Seen};

/// The grace a kill gives the tree between its TERM and its KILL.
const GRACE: Duration = Duration::from_secs(1);

/// Accumulate PTY output until `pattern` shows up, or panic at `deadline`.
fn read_until(events: &Receiver<Seen>, pattern: &str, deadline: Duration) -> String {
    let started = Instant::now();
    let mut seen = String::new();
    while started.elapsed() < deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(Seen::Output(bytes)) => {
                seen.push_str(&String::from_utf8_lossy(&bytes));
                if seen.contains(pattern) {
                    return seen;
                }
            }
            Ok(Seen::Exited(info)) => {
                panic!("child exited ({info:?}) before {pattern:?}; output: {seen}")
            }
            Err(_) => {}
        }
    }
    panic!("timed out waiting for {pattern:?}; output so far: {seen}");
}

/// Wait for the final `Exited` event, or panic at `deadline`.
fn wait_exit(events: &Receiver<Seen>, deadline: Duration) {
    let started = Instant::now();
    while started.elapsed() < deadline {
        if let Ok(Seen::Exited(_)) = events.recv_timeout(Duration::from_millis(200)) {
            return;
        }
    }
    panic!("timed out waiting for the exit event");
}

/// True while `pid` is signalable (exists, possibly a zombie).
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 probes existence without delivering anything.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn spawn_sh(script: &str) -> (PtySession, Receiver<Seen>) {
    let (session, output) = PtySession::spawn(PtySpec {
        command: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        size: TermSize::default(),
    })
    .expect("spawn sh");
    (session, read(output))
}

#[test]
fn kill_reaches_backgrounded_children() {
    // The shell prints the background child's pid, then blocks in `wait` —
    // exactly the shape of a run preset that forks a helper.
    let (session, events) = spawn_sh("sleep 30 & echo \"BG=$!\"; wait");
    let output = read_until(&events, "BG=", Duration::from_secs(5));

    let bg_pid: i32 = output
        .split("BG=")
        .nth(1)
        .and_then(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .expect("background pid in output");
    assert!(
        alive(bg_pid),
        "background child should be running before kill"
    );

    session.kill(GRACE).expect("kill");
    wait_exit(&events, Duration::from_secs(5));

    assert_gone(bg_pid);
}

// A slave closing can deliver EOF while the job still lives. Check the
// job itself, allowing for the kernel to reap a zombie.
fn assert_gone(bg_pid: i32) {
    let started = Instant::now();
    while alive(bg_pid) && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!alive(bg_pid), "background child leaked past kill()");
}

#[test]
fn asking_a_tree_to_stop_is_not_the_same_as_making_it() {
    // The two halves `kill` runs back to back, taken apart — this is the pair
    // a fleet shutdown drives itself, so that it can ask everyone at once and
    // wait for them together instead of paying the grace period per session.
    let (session, events) = spawn_sh("trap '' TERM; echo READY; sleep 30");
    read_until(&events, "READY", Duration::from_secs(5));
    assert!(
        !session.has_exited(),
        "still running before anything is sent"
    );

    session.signal_stop().expect("signal_stop");
    // A tree that swallows SIGTERM outlives the ask. That is the entire
    // reason a shutdown has to WAIT before deciding nothing more is coming:
    // asking is not evidence of anything.
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        !session.has_exited(),
        "a TERM-immune tree must survive signal_stop",
    );

    session.force_stop();
    wait_exit(&events, Duration::from_secs(5));
    assert!(session.has_exited(), "reaped after force_stop");
}

#[test]
fn kill_escalates_to_sigkill_for_term_immune_trees() {
    // A shell that swallows SIGTERM stands in for a misbehaving process; only
    // the SIGKILL escalation after the grace can end it.
    let (session, events) = spawn_sh("trap '' TERM; echo READY; sleep 30");
    read_until(&events, "READY", Duration::from_secs(5));

    session.kill(GRACE).expect("kill");
    // Exit arrives only after the grace; 5s more leaves CI headroom.
    wait_exit(&events, GRACE + Duration::from_secs(5));
}

#[test]
fn closing_an_interactive_shell_hangs_up_jobs_in_other_process_groups() {
    // A job-control shell gives each job a group of its own.
    let mut spec = PtySpec::command("/bin/bash", TermSize::default());
    spec.env.push(("HISTFILE".into(), "/dev/null".into()));
    spec.args = [
        "--noprofile",
        "--norc",
        "-i",
        "-c",
        // Bash can report $! before the child has reset its inherited signal
        // handlers. Let the job announce itself, then keep its PID across exec.
        "/bin/sh -c 'echo BG=$$ READY; exec sleep 10' & wait",
    ]
    .map(String::from)
    .into();
    let (session, output) =
        PtySession::spawn_without(spec, &["BASH_ENV", "KEEPDECK_"], StopSignal::Hangup)
            .expect("spawn interactive bash");
    let events = read(output);
    let output = read_until(&events, " READY", Duration::from_secs(5));
    let bg: i32 = output
        .split_once("BG=")
        .unwrap()
        .1
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    // SAFETY: query only the process group of the job we started.
    assert_eq!(unsafe { libc::getpgid(bg) }, bg);
    session.kill(GRACE).expect("close interactive terminal");
    wait_exit(&events, Duration::from_secs(5));
    assert_gone(bg);
}
