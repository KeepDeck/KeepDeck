//! Integration tests for [`PtySession`] — they spawn real processes in a PTY and
//! assert the streamed events. Unix-only commands (`echo`, `sh`, `cat`).

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use keepdeck_pty::{ExitInfo, PtySession, PtySpec, TermSize};

mod support;
use support::{read, Seen};

/// The grace a kill gives the tree between its TERM and its KILL.
const GRACE: Duration = Duration::from_secs(1);

fn spec(command: &str, args: &[&str]) -> PtySpec {
    PtySpec {
        command: command.to_string(),
        args: args.iter().map(|s| s.to_string()).collect(),
        env: Vec::new(),
        env_defaults: Vec::new(),
        cwd: None,
        size: TermSize::default(),
    }
}

/// Drain events until `Exited` (or timeout), returning accumulated output and the
/// exit info if the session ended in time.
fn run_to_exit(rx: &Receiver<Seen>, timeout: Duration) -> (Vec<u8>, Option<ExitInfo>) {
    let mut out = Vec::new();
    let deadline = Instant::now() + timeout;
    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(remaining) {
            Ok(Seen::Output(bytes)) => out.extend_from_slice(&bytes),
            Ok(Seen::Exited(info)) => return (out, Some(info)),
            Err(_) => break,
        }
    }
    (out, None)
}

/// Spawn `spec` and read its output on a thread of its own.
fn spawn(spec: PtySpec) -> std::io::Result<(PtySession, Receiver<Seen>)> {
    let (session, output) = PtySession::spawn(spec)?;
    Ok((session, read(output)))
}

#[test]
fn streams_command_output_then_exits() {
    let (_session, rx) = spawn(spec("echo", &["keepdeck"])).expect("spawn echo");
    let (out, exit) = run_to_exit(&rx, Duration::from_secs(5));

    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("keepdeck"), "output was: {text:?}");

    let exit = exit.expect("should report an exit");
    assert!(exit.success, "echo should succeed");
    assert_eq!(exit.code, Some(0));
}

#[test]
fn an_unusable_explicit_cwd_fails_instead_of_running_in_home() {
    use std::{fs, io::ErrorKind, os::unix::fs::symlink};

    let home = std::env::temp_dir().join(format!("keepdeck-pty-home-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let cwd = home.join("project");
    let target = home.join("target");
    let mut child = spec("/bin/pwd", &["-P"]);
    child
        .env
        .push(("HOME".into(), home.to_str().unwrap().into()));
    child.cwd = Some(cwd.clone());
    let attempt = || {
        spawn(child.clone())
            .map(|(_session, rx)| run_to_exit(&rx, Duration::from_secs(5)))
            .map_err(|error| error.kind())
    };

    fs::create_dir(&cwd).unwrap();
    fs::remove_dir(&cwd).unwrap();
    let missing = attempt();
    fs::write(&cwd, b"").unwrap();
    let file = attempt();
    fs::rename(&cwd, &target).unwrap();
    symlink(&target, &cwd).unwrap();
    let linked_file = attempt();
    fs::remove_file(&target).unwrap();
    fs::create_dir(&target).unwrap();
    let restored = attempt();
    let expected = target.canonicalize().unwrap();
    fs::remove_dir_all(&home).unwrap();

    assert_eq!(missing, Err(ErrorKind::NotFound));
    assert_eq!(file, Err(ErrorKind::NotADirectory));
    assert_eq!(linked_file, Err(ErrorKind::NotADirectory));
    let (out, exit) = restored.unwrap();
    assert!(exit.unwrap().success);
    assert_eq!(
        String::from_utf8_lossy(&out).trim_end(),
        expected.to_str().unwrap()
    );
}

#[test]
fn reports_nonzero_exit_code() {
    let (_session, rx) = spawn(spec("sh", &["-c", "exit 3"])).expect("spawn sh");
    let (_out, exit) = run_to_exit(&rx, Duration::from_secs(5));

    let exit = exit.expect("should report an exit");
    assert!(!exit.success);
    assert_eq!(exit.code, Some(3));
}

#[test]
fn echoes_written_input() {
    // `cat` re-emits whatever is written to its stdin.
    let (session, rx) = spawn(spec("cat", &[])).expect("spawn cat");
    session.write(b"ping\n").expect("write to pty");

    let mut seen = String::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Seen::Output(bytes)) => {
                seen.push_str(&String::from_utf8_lossy(&bytes));
                if seen.contains("ping") {
                    break;
                }
            }
            Ok(Seen::Exited(_)) => break,
            Err(_) => {}
        }
    }
    assert!(seen.contains("ping"), "expected echoed input, saw: {seen:?}");

    session.kill(GRACE).expect("kill cat");
    let (_out, exit) = run_to_exit(&rx, Duration::from_secs(5));
    assert!(exit.is_some(), "session should terminate after kill");
}

#[test]
fn resize_succeeds_on_live_session() {
    let (session, _rx) = spawn(spec("cat", &[])).expect("spawn cat");
    session.resize(120, 40).expect("resize a live pty should succeed");
}

#[test]
fn kill_lands_while_a_write_is_blocked_on_a_hung_child() {
    use std::sync::Arc;

    // `sleep` never reads stdin: the PTY input buffer fills and a large write
    // blocks holding the writer lock. Kill must not queue behind it — one
    // shared lock here turned a hung agent into an uncloseable pane.
    let (session, rx) = spawn(spec("sleep", &["30"])).expect("spawn sleep");
    let session = Arc::new(session);

    let writer = session.clone();
    std::thread::spawn(move || {
        // Far larger than any PTY input buffer, so write_all stays blocked
        // until the child dies; the thread then ends on the write error.
        let flood = vec![b'x'; 8 * 1024 * 1024];
        let _ = writer.write(&flood);
    });
    std::thread::sleep(Duration::from_millis(300));

    session
        .kill(GRACE)
        .expect("kill must not block behind the write");
    let (_out, exit) = run_to_exit(&rx, Duration::from_secs(10));
    let exit = exit.expect("child should exit after kill despite the blocked write");
    assert!(!exit.success, "sleep was killed, not completed");
}

#[test]
fn child_environment_selects_a_utf8_locale() {
    // Children must always end up under a UTF-8 locale: inherited from the
    // host env when it has one, injected by the spawn otherwise (GUI-launched
    // apps get launchd's LANG-less env, where pbcopy in a pane would garble
    // non-ASCII text as MacRoman).
    let (_session, rx) = spawn(spec(
        "sh",
        &["-c", r#"printf '<%s|%s|%s>' "$LC_ALL" "$LC_CTYPE" "$LANG""#],
    ))
    .expect("spawn sh");
    let (out, exit) = run_to_exit(&rx, Duration::from_secs(5));

    assert!(exit.expect("should exit").success);
    let text = String::from_utf8_lossy(&out).to_lowercase().replace('-', "");
    assert!(
        text.contains("utf8"),
        "child locale vars carry no UTF-8: {text:?}"
    );
}

#[test]
fn missing_command_is_handled() {
    // Either the spawn errors outright, or the child terminates non-successfully;
    // both are acceptable — what matters is we don't hang or panic.
    match spawn(spec("keepdeck-no-such-binary-xyz", &[])) {
        Err(_) => {}
        Ok((_session, rx)) => {
            let (_out, exit) = run_to_exit(&rx, Duration::from_secs(5));
            let exit = exit.expect("a missing command should still terminate");
            assert!(!exit.success, "a missing command must not report success");
        }
    }
}

/// A session handle dropped while its child still runs — the app's exit
/// lets go of a session that would not stop — writes nothing into the
/// terminal: no end of input for the terminal to echo into the output.
#[test]
fn a_handle_dropped_while_the_child_runs_puts_no_echo_in_the_output() {
    // The child runs on until the test lets it go, by a file it waits for —
    // ten seconds at most, should the test fail before it writes it.
    let go = std::env::temp_dir().join(format!("keepdeck-pty-go-{}", std::process::id()));
    let _ = std::fs::remove_file(&go);
    let (session, rx) = spawn(spec(
        "sh",
        &[
            "-c",
            r#"printf READY; i=0; while [ ! -e "$1" ] && [ $i -lt 200 ]; do sleep 0.05; i=$((i+1)); done; printf child-ok"#,
            "sh",
            go.to_str().expect("a UTF-8 temp path"),
        ],
    ))
    .expect("spawn sh");
    let mut out = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !String::from_utf8_lossy(&out).contains("READY") {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("READY in time");
        match rx.recv_timeout(remaining) {
            Ok(Seen::Output(bytes)) => out.extend_from_slice(&bytes),
            other => panic!("before READY: {other:?}"),
        }
    }
    drop(session);
    std::fs::write(&go, b"").expect("let the child go");

    let (rest, exit) = run_to_exit(&rx, Duration::from_secs(5));
    let _ = std::fs::remove_file(&go);
    let rest = String::from_utf8_lossy(&rest);
    assert!(exit.is_some(), "the child ran to its end");
    assert!(!rest.contains("^D"), "the output was: {rest:?}");
    assert_eq!(rest, "child-ok");
}
