//! Bounded, non-interactive runs of child processes: the discipline, owned
//! once.
//!
//! Everything here exists because a child that misbehaves must cost the app
//! nothing — not a deadlock, not a lost answer, not a parked thread. The
//! rules were learned on `--version` probes and generalize to any
//! fire-and-tell-me-what-you-said call:
//!
//! - Output goes to a temporary FILE, not a pipe. A pipe holds 64 KB and
//!   then blocks the writer, and nothing drains it while the poll loop runs
//!   — so a program whose output says more than that would deadlock until
//!   the deadline killed it. Worse, `wait_with_output` waits for the pipe to
//!   CLOSE, which a grandchild holding the inherited write end can put off
//!   forever — parking a pool thread with no deadline on it. A file has
//!   neither property.
//! - ONE handle, cloned — not two `reopen()`s. `reopen` opens the path
//!   again, which makes a separate file description with its own offset, so
//!   whichever stream wrote second started at byte 0 and erased the other.
//!   `try_clone` shares one description, so stdout and stderr interleave.
//! - The file has no name: it is unlinked as it is made. A named one is
//!   removed by its Drop, and the app ends by `process::exit`, which runs
//!   none — a run the exit cut short left its file in the temp folder.
//! - The wait is bounded, because a program that never exits would
//!   otherwise hold a pool thread for the life of the app. Nothing waits on
//!   these answers, but "nothing waits" is not "anything goes".
//! - The child is a helper ([`keepdeck_proc`]): its kill reaches what it
//!   started, and the app's exit stops it — the deadline lives on a thread
//!   that dies with the app.
//! - Input goes the same way, from a file with no name: a pipe would block
//!   the app on a program that does not read, where a file waits for nobody
//!   and ends by itself.
//! - The read-back is through the descriptor already held — with no name
//!   there is no path to re-open, and a path resolved twice can resolve to
//!   two different things (the rule the inbox follows).

use std::fs::File;
use std::io::{self, Read as _, Seek as _, Write as _};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use keepdeck_proc::Helper;

/// What a bounded run came back with: whether the child exited 0 within the
/// budget, and up to `max_bytes` of what it said on either stream. A caller
/// that only parses output may ignore `success` (a banner printed by a
/// failing run is still the answer to "which protocol is this"); a caller
/// that asked for an EFFECT reads it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BoundedOutput {
    pub(crate) success: bool,
    pub(crate) said: Vec<u8>,
}

/// Run `command` with its stdin closed and both output streams captured into
/// one temporary file; wait up to `timeout`, kill on
/// expiry, and return up to `max_bytes` of what it said on either stream.
///
/// The two failures are told APART, because they mean opposite things to a
/// caller: [`RunFailure::Refused`] is "this never started" (a bad argument,
/// a NUL in the environment, a missing binary), answered in microseconds,
/// while [`RunFailure::TimedOut`] is "it started and would not stop". A
/// caller that reports the second for the first tells the reader to look for
/// a hang that never happened. Lossy by construction: a program that emits one byte of
/// Latin-1, or a multi-byte character straddling the cap, must not cost the
/// output printed before it — `read_to_string` would have failed the whole
/// run on either.
#[derive(Debug)]
pub(crate) enum RunFailure {
    /// The child never started, or its own plumbing could not be built.
    Refused(String),
    /// It started and did not finish inside the budget; it has been killed.
    TimedOut,
}

pub(crate) fn run_bounded(
    command: &mut Command,
    timeout: Duration,
    max_bytes: u64,
) -> Result<BoundedOutput, RunFailure> {
    let mut sink = tempfile::tempfile().map_err(refused)?;
    // One description, shared: see the module comment on `reopen` vs
    // `try_clone`.
    let out = sink.try_clone().map_err(refused)?;
    let err = sink.try_clone().map_err(refused)?;
    let status = run(command.stdin(Stdio::null()).stdout(out).stderr(err), timeout, Helper::wait_until)?;
    // The child has EXITED by here, so a failure reading back what it said
    // is not a failure to run it — and reporting it as one would send a
    // reader looking for a start that happened. The exit status is the
    // answer either way; an unreadable sink costs the output, not the run.
    let said = read_back(&mut sink, max_bytes).unwrap_or_default();
    Ok(BoundedOutput {
        success: status.success(),
        said,
    })
}

/// What a run read for its answer came back with.
#[derive(Debug)]
pub(crate) struct BoundedAnswer {
    pub(crate) success: bool,
    /// All it wrote to stdout, and nothing of its stderr.
    pub(crate) stdout: Vec<u8>,
}

/// Why a run read for its answer has none.
#[derive(Debug)]
pub(crate) enum ReadFailure {
    Run(RunFailure),
    /// It printed more than may be read: a part of an answer is none.
    TooMuch,
    /// It ended, and what it printed could not be read back.
    Unreadable,
}

/// Run `command` for what it prints: `input` is its whole stdin, or it has
/// none, and its stdout comes back whole or not at all. Its stderr is
/// dropped. Bounded as [`run_bounded`] is, and stopped as soon as it is seen
/// to have printed more than `max_bytes`: one that prints without end would
/// fill the disk until its time is over.
pub(crate) fn read_bounded(
    command: &mut Command,
    input: Option<&[u8]>,
    timeout: Duration,
    max_bytes: u64,
) -> Result<BoundedAnswer, ReadFailure> {
    let unmade = |e| ReadFailure::Run(refused(e));
    let stdin = input.map_or_else(|| Ok(Stdio::null()), |text| holding(text).map(Stdio::from));
    let mut sink = tempfile::tempfile().map_err(unmade)?;
    let out = sink.try_clone().map_err(unmade)?;
    let command = command.stdin(stdin.map_err(unmade)?).stdout(out).stderr(Stdio::null());
    let too_much = || sink.metadata().is_ok_and(|file| file.len() > max_bytes);
    let status = run(command, timeout, |child, deadline| wait_unless(child, deadline, too_much))
        .map_err(|failure| if too_much() { ReadFailure::TooMuch } else { ReadFailure::Run(failure) })?;
    let stdout = read_back(&mut sink, max_bytes + 1).map_err(|_| ReadFailure::Unreadable)?;
    if stdout.len() as u64 > max_bytes {
        return Err(ReadFailure::TooMuch);
    }
    Ok(BoundedAnswer {
        success: status.success(),
        stdout,
    })
}

/// A file with no name that holds `text`, to be read from its start.
fn holding(text: &[u8]) -> io::Result<File> {
    let mut file = tempfile::tempfile()?;
    file.write_all(text)?;
    file.rewind()?;
    Ok(file)
}

fn read_back(sink: &mut File, max_bytes: u64) -> io::Result<Vec<u8>> {
    let mut said = Vec::new();
    sink.rewind()?;
    sink.take(max_bytes).read_to_end(&mut said)?;
    Ok(said)
}

fn refused(e: io::Error) -> RunFailure {
    RunFailure::Refused(e.to_string())
}

/// How often a run is looked at while its output is held to a limit.
const LOOK: Duration = Duration::from_millis(50);

/// [`Helper::wait_until`], given up early once `stop` holds.
fn wait_unless(child: &mut Helper, deadline: Instant, stop: impl Fn() -> bool) -> Option<ExitStatus> {
    loop {
        let look = deadline.min(Instant::now() + LOOK);
        let ended = child.wait_until(look);
        // Back without an exit before it was due: the wait itself failed.
        let failed = Instant::now() < look;
        if ended.is_some() || failed || look == deadline || stop() {
            return ended;
        }
    }
}

/// Start `command`, its streams already given, and `wait` for its exit up to
/// `timeout`. One it gave up on is killed.
fn run(
    command: &mut Command,
    timeout: Duration,
    wait: impl FnOnce(&mut Helper, Instant) -> Option<ExitStatus>,
) -> Result<ExitStatus, RunFailure> {
    let mut child = keepdeck_proc::spawn(command).map_err(refused)?;
    // Out of time, or the wait itself failed — which says nothing about the
    // child, so it may well still be running. One exit, so the kill cannot
    // be right on one path and missing on the other: that is exactly how a
    // process was left behind here.
    let Some(status) = wait(&mut child, Instant::now() + timeout) else {
        child.kill_tree();
        let _ = child.wait();
        return Err(RunFailure::TimedOut);
    };
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(script);
        command
    }

    #[test]
    fn captures_what_a_timely_program_says() {
        let mut command = sh("echo out; echo err >&2");
        let output = run_bounded(&mut command, Duration::from_secs(5), 8 * 1024)
            .expect("a timely sh answers");
        assert!(output.success);
        let text = String::from_utf8_lossy(&output.said);
        assert!(text.contains("out"), "stdout lost: {text:?}");
        assert!(text.contains("err"), "stderr lost: {text:?}");
    }

    #[test]
    fn a_program_that_never_exits_is_reported_as_timed_out() {
        let mut command = sh("sleep 30");
        let failure = run_bounded(&mut command, Duration::from_millis(150), 8 * 1024)
            .expect_err("a sleeping program must not answer");
        assert!(
            matches!(failure, RunFailure::TimedOut),
            "a hang must not read as a refusal: {failure:?}",
        );
    }

    /// The kill at the deadline is the program's group's: what it started
    /// goes with it, where a kill of the program alone left it running.
    #[test]
    fn a_timed_out_program_takes_the_children_it_started_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("child");
        let mut command = sh(&format!("sleep 30 & echo $! > '{}'; wait", file.display()));
        let failure = run_bounded(&mut command, Duration::from_millis(300), 8 * 1024)
            .expect_err("a waiting program must not answer");
        assert!(matches!(failure, RunFailure::TimedOut), "{failure:?}");

        let child: libc::pid_t = std::fs::read_to_string(&file)
            .expect("the program wrote its child's pid")
            .trim()
            .parse()
            .unwrap();
        // Its orphan is reaped by init, not at once.
        let since = Instant::now();
        // SAFETY: kill(2) with no signal sends nothing; it only asks.
        while unsafe { libc::kill(child, 0) } == 0 {
            if since.elapsed() > Duration::from_secs(1) {
                // SAFETY: the test's own leftover, so it does not outlive it.
                unsafe { libc::kill(child, libc::SIGKILL) };
                panic!("the timed-out program's child outlived the kill");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What a program says goes to a file with no name, so a run the app's
    /// exit cuts short leaves no file behind: the program sees its stdout
    /// linked nowhere.
    #[test]
    fn what_a_program_says_goes_to_a_file_with_no_name() {
        let mut command = sh("perl -e 'print((stat(STDOUT))[3])'");
        let output = run_bounded(&mut command, Duration::from_secs(5), 8 * 1024)
            .expect("a timely perl answers");
        assert_eq!(
            String::from_utf8_lossy(&output.said),
            "0",
            "the links to the sink"
        );
    }

    #[test]
    fn the_cap_truncates_rather_than_fails() {
        let mut command = sh("echo out; yes x | head -c 100000");
        let output = run_bounded(&mut command, Duration::from_secs(5), 1024)
            .expect("output under the deadline");
        assert_eq!(output.said.len(), 1024);
    }

    /// Megabytes each way: a pipe would have blocked one side for good.
    #[test]
    fn a_program_gets_its_whole_input_and_its_stdout_comes_back_apart() {
        let input = vec![b'x'; 1024 * 1024];
        let read = |script: &str, input: Option<&[u8]>| {
            read_bounded(&mut sh(script), input, Duration::from_secs(5), 1024 * 1024).expect("a timely sh answers")
        };
        let answer = read("echo noise >&2; cat; exit 3", Some(&input));
        assert!(!answer.success);
        assert!(answer.stdout == input, "{} bytes came back", answer.stdout.len());
        assert_eq!(read("cat; echo end", None).stdout, b"end\n", "no input ends at once");
    }

    #[test]
    fn an_answer_over_the_limit_is_none_and_not_a_part_of_it() {
        let read = |bytes: u32| {
            let mut command = sh(&format!("head -c {bytes} /dev/zero"));
            read_bounded(&mut command, None, Duration::from_secs(5), 1024)
        };
        assert_eq!(read(1024).expect("just the limit").stdout.len(), 1024);
        assert!(matches!(read(1025), Err(ReadFailure::TooMuch)));
    }

    /// The loop prints slowly enough to do no harm where it is not stopped.
    #[test]
    fn a_program_that_prints_without_end_is_stopped_at_the_limit() {
        let mut command = sh("while :; do echo more; done");
        let since = Instant::now();
        let answer = read_bounded(&mut command, None, Duration::from_secs(20), 1024);
        assert!(matches!(answer, Err(ReadFailure::TooMuch)), "{answer:?}");
        assert!(since.elapsed() < Duration::from_secs(5), "stopped after {:?}", since.elapsed());
    }

    #[test]
    fn a_program_that_cannot_spawn_is_reported_as_refused() {
        // The distinction that matters to whoever reads the message: this
        // never started, so nobody should go looking for a hang.
        let mut command = Command::new("/nonexistent/keepdeck/nothing");
        command.env("PATH", OsStr::new("/usr/bin:/bin"));
        let failure = run_bounded(&mut command, Duration::from_secs(1), 8 * 1024)
            .expect_err("a missing program cannot answer");
        assert!(
            matches!(failure, RunFailure::Refused(_)),
            "a refusal must not read as a hang: {failure:?}",
        );
    }
}
