//! A signal that ends the app is a quit.
//!
//! SIGTERM (`kill`, or launchd ending a session the app is still in), SIGINT
//! (^C in the terminal that started it) and SIGHUP (that terminal closing)
//! end a process at once by default: none of the app's quit runs — not the
//! session table's shutdown, which takes the agents and what they own with
//! the app — and what the app started is left behind. [`route`] hands the
//! first of them to the caller instead, which asks the app's quit: the app
//! leaves the way it does when a person quits it.
//!
//! Nothing runs in a signal handler. The handler installed does nothing at
//! all — it is there only so that the signal no longer ends the process — and
//! a thread learns of the signal from a kqueue: EVFILT_SIGNAL records every
//! signal sent to the process, whatever its handler. A handler, unlike an
//! ignored signal, is not inherited across exec, so what the app starts keeps
//! the default actions.
//!
//! Once. The handler is one the kernel takes away as it delivers the signal
//! (SA_RESETHAND), and the thread gives the other signals their default
//! action back before the caller hears of the first: a second signal ends the
//! process at once, as any did before — a quit that hangs can still be ended,
//! and nothing is cleaned up twice. The thread leaves the first signal's
//! action to the kernel: it hears of a signal when it is sent, which can be
//! before a thread takes it, and a default action given back in between
//! would end the process by the very signal that asked the quit.
//!
//! A signal the app was started with ignored — a script's background `&`
//! ignores SIGINT, `nohup` SIGHUP — stays ignored, as it was.

#![cfg(target_os = "macos")]

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::{mem, ptr, thread};

/// The signals that ask the app's quit.
const QUIT: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// The handler: nothing. It only keeps the signal from ending the process;
/// the kqueue tells the thread.
extern "C" fn noted(_: libc::c_int) {}

/// From now on, the first of SIGTERM, SIGINT and SIGHUP this process gets
/// calls `quit` with that signal, once, on a thread of its own; after it, each
/// ends the process as it did before. A signal the process was started with
/// ignored stays ignored and calls nothing. Called once, by the app's start.
pub(crate) fn route(quit: impl FnOnce(libc::c_int) + Send + 'static) -> io::Result<()> {
    let mut routed = Vec::new();
    for signal in QUIT {
        if disposition(signal)? != libc::SIG_IGN {
            routed.push(signal);
        }
    }
    if routed.is_empty() {
        return Ok(());
    }
    // SAFETY: kqueue(2) takes nothing; the descriptor it returns is checked.
    let queue = unsafe { libc::kqueue() };
    if queue < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new descriptor that nothing else owns.
    let queue = unsafe { OwnedFd::from_raw_fd(queue) };
    // Watched before the handlers go in: a signal in between still ends the
    // process, as before, rather than going unheard.
    let watch: Vec<libc::kevent> = routed
        .iter()
        .map(|&signal| libc::kevent {
            ident: signal as libc::uintptr_t,
            filter: libc::EVFILT_SIGNAL,
            flags: libc::EV_ADD,
            fflags: 0,
            data: 0,
            udata: ptr::null_mut(),
        })
        .collect();
    // SAFETY: the changes are `watch.len()` valid kevents; no events are read.
    let added = unsafe {
        libc::kevent(
            queue.as_raw_fd(),
            watch.as_ptr(),
            watch.len() as libc::c_int,
            ptr::null_mut(),
            0,
            ptr::null(),
        )
    };
    if added < 0 {
        return Err(io::Error::last_os_error());
    }
    let heard = routed.clone();
    thread::Builder::new()
        .name("keepdeck quit signal".to_string())
        .spawn(move || match first(&queue) {
            Ok(signal) => {
                for &other in heard.iter().filter(|&&other| other != signal) {
                    let _ = act(other, libc::SIG_DFL);
                }
                quit(signal);
            }
            Err(error) => {
                for &signal in &heard {
                    let _ = act(signal, libc::SIG_DFL);
                }
                log::warn!(
                    "quit signals: no longer heard, a signal ends the app as before: {error}"
                );
            }
        })?;
    for (at, &signal) in routed.iter().enumerate() {
        if let Err(error) = act(
            signal,
            noted as extern "C" fn(libc::c_int) as libc::sighandler_t,
        ) {
            for &undone in &routed[..at] {
                let _ = act(undone, libc::SIG_DFL);
            }
            return Err(error);
        }
    }
    Ok(())
}

/// What `signal` does now: a function, or SIG_DFL or SIG_IGN.
fn disposition(signal: libc::c_int) -> io::Result<libc::sighandler_t> {
    // SAFETY: an all-zero sigaction is a valid value to be written over.
    let mut now: libc::sigaction = unsafe { mem::zeroed() };
    // SAFETY: no new action; `now` is valid for the call.
    if unsafe { libc::sigaction(signal, ptr::null(), &mut now) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(now.sa_sigaction)
}

/// `signal`'s action becomes `handler`: a function, or SIG_DFL or SIG_IGN.
/// A function is taken away as the signal is delivered to it, the default
/// action back; system calls it interrupts start again.
fn act(signal: libc::c_int, handler: libc::sighandler_t) -> io::Result<()> {
    // SAFETY: an all-zero sigaction is a valid value; its fields are set below.
    let mut action: libc::sigaction = unsafe { mem::zeroed() };
    action.sa_sigaction = handler;
    action.sa_flags = libc::SA_RESETHAND | libc::SA_RESTART;
    // SAFETY: `action.sa_mask` is valid for the call.
    unsafe { libc::sigemptyset(&mut action.sa_mask) };
    // SAFETY: `action` is a valid sigaction; the old one is not asked for.
    if unsafe { libc::sigaction(signal, &action, ptr::null_mut()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The first signal `queue` watches that the process gets.
fn first(queue: &OwnedFd) -> io::Result<libc::c_int> {
    loop {
        // SAFETY: an all-zero kevent is a valid value to be written over.
        let mut event: libc::kevent = unsafe { mem::zeroed() };
        // SAFETY: no changes; room for one event, valid for the call; no
        // timeout.
        let got = unsafe {
            libc::kevent(
                queue.as_raw_fd(),
                ptr::null(),
                0,
                &mut event,
                1,
                ptr::null(),
            )
        };
        if got == 1 {
            return Ok(event.ident as libc::c_int);
        }
        let error = io::Error::last_os_error();
        if got < 0 && error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Command, ExitStatus};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// The scenario a copy of this test binary plays in [`copy_plays_its_scenario`];
    /// unset in the run itself, where that test does nothing.
    const SCENARIO: &str = "KEEPDECK_QUIT_SIGNAL_SCENARIO";

    /// What a copy of this binary said and how it ended, playing `scenario`:
    /// signals are the whole process's, so each scenario has a process of
    /// its own. `held`: every thread of the copy starts with the quit signals
    /// blocked, so a signal sent to it waits for a thread to let it in.
    fn play(scenario: &str, held: bool) -> (Vec<String>, ExitStatus) {
        let mut copy = Command::new(std::env::current_exe().expect("this test binary"));
        copy.args([
            "quit_signal::tests::copy_plays_its_scenario",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(SCENARIO, scenario);
        if held {
            let quit = set(&QUIT);
            // SAFETY: between fork and exec, only pthread_sigmask(2), which
            // is async-signal-safe. std clears the child's mask before this
            // runs, and exec keeps the one set here: every thread of the copy
            // starts with it.
            unsafe {
                copy.pre_exec(move || {
                    match libc::pthread_sigmask(libc::SIG_BLOCK, &quit, ptr::null_mut()) {
                        0 => Ok(()),
                        error => Err(io::Error::from_raw_os_error(error)),
                    }
                });
            }
        }
        let out = copy.output().expect("a copy of this test binary runs");
        let said = String::from_utf8_lossy(&out.stdout)
            .lines()
            // The harness may have begun the line with the test's name.
            .filter_map(|line| line.split_once("copy: ").map(|(_, said)| said.to_string()))
            .collect();
        (said, out.status)
    }

    /// The set of `signals`.
    fn set(signals: &[libc::c_int]) -> libc::sigset_t {
        // SAFETY: an all-zero sigset_t is a valid value; sigemptyset sets it.
        let mut set: libc::sigset_t = unsafe { mem::zeroed() };
        // SAFETY: `set` is valid for each call.
        unsafe { libc::sigemptyset(&mut set) };
        for &signal in signals {
            // SAFETY: as above.
            unsafe { libc::sigaddset(&mut set, signal) };
        }
        set
    }

    /// Whether `thread`, of this process, waits in the kernel now.
    fn waits(thread: libc::mach_port_t) -> bool {
        // SAFETY: an all-zero thread_basic_info is a valid value to be
        // written over.
        let mut info: libc::thread_basic_info = unsafe { mem::zeroed() };
        let mut words = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: `info` has room for `words` words; `thread` names a thread
        // that runs.
        let got = unsafe {
            libc::thread_info(
                thread,
                libc::THREAD_BASIC_INFO as libc::thread_flavor_t,
                (&mut info as *mut libc::thread_basic_info).cast(),
                &mut words,
            )
        };
        assert_eq!(got, libc::KERN_SUCCESS, "the thread's state");
        info.run_state == libc::TH_STATE_WAITING
    }

    /// What `signal` does now, in the copy's words.
    fn does(signal: libc::c_int) -> &'static str {
        match disposition(signal).expect("a disposition") {
            libc::SIG_DFL => "default",
            libc::SIG_IGN => "ignored",
            _ => "handled",
        }
    }

    /// The first SIGTERM asks the quit, once, with SIGINT's and SIGHUP's
    /// default actions already back, and the process lives on to quit; a
    /// SIGINT after it ends the process, as a signal did before.
    #[test]
    fn a_sigterm_asks_the_quit_once_and_a_sigint_after_it_ends_the_process() {
        let (said, ended) = play("term, then int", false);
        assert_eq!(said, ["quit 15, 2 default, 1 default"], "{ended:?}");
        assert_eq!(ended.signal(), Some(libc::SIGINT), "said {said:?}");
    }

    /// The first SIGINT asks the quit, once, with SIGTERM's and SIGHUP's
    /// default actions already back; a second SIGINT ends the process.
    #[test]
    fn a_sigint_asks_the_quit_once_and_a_second_one_ends_the_process() {
        let (said, ended) = play("int, then int", false);
        assert_eq!(said, ["quit 2, 15 default, 1 default"], "{ended:?}");
        assert_eq!(ended.signal(), Some(libc::SIGINT), "said {said:?}");
    }

    /// The first SIGHUP asks the quit, once, with SIGTERM's and SIGINT's
    /// default actions already back; a second SIGHUP ends the process.
    #[test]
    fn a_sighup_asks_the_quit_once_and_a_second_one_ends_the_process() {
        let (said, ended) = play("hup, then hup", false);
        assert_eq!(said, ["quit 1, 15 default, 2 default"], "{ended:?}");
        assert_eq!(ended.signal(), Some(libc::SIGHUP), "said {said:?}");
    }

    /// A process started with SIGINT ignored goes on ignoring it, before
    /// the quit and after; SIGTERM still asks the quit.
    #[test]
    fn a_signal_the_app_was_started_ignoring_stays_ignored() {
        let (said, ended) = play("int ignored", false);
        assert_eq!(
            said,
            ["quit 15, 2 ignored, 1 default", "outlived 2"],
            "{ended:?}"
        );
        assert!(ended.success(), "said {said:?}: {ended:?}");
    }

    /// A process started with SIGHUP ignored, as `nohup` starts it, goes on
    /// ignoring it, before the quit and after; SIGTERM still asks the quit.
    #[test]
    fn a_sighup_the_app_was_started_ignoring_stays_ignored() {
        let (said, ended) = play("hup ignored", false);
        assert_eq!(
            said,
            ["quit 15, 2 default, 1 ignored", "outlived 1"],
            "{ended:?}"
        );
        assert!(ended.success(), "said {said:?}: {ended:?}");
    }

    /// A SIGTERM no thread takes until the quit has been asked is still the
    /// handler's then, and does not end the process: the thread that heard
    /// it left its action alone.
    #[test]
    fn a_sigterm_taken_only_after_the_quit_does_not_end_the_process() {
        let (said, ended) = play("term held", true);
        assert_eq!(
            said,
            ["quit 15, 2 default, 1 default", "held 15 handled"],
            "{ended:?}"
        );
        assert!(ended.success(), "said {said:?}: {ended:?}");
    }

    /// A read the SIGTERM lands in goes on after the handler, rather than
    /// fail with EINTR: the handler asks the system calls it interrupts to
    /// start again.
    #[test]
    fn a_read_the_sigterm_lands_in_goes_on() {
        let (said, ended) = play("term in a read", true);
        assert_eq!(
            said,
            ["quit 15, 2 default, 1 default", "read 1 byte"],
            "{ended:?}"
        );
        assert!(ended.success(), "said {said:?}: {ended:?}");
    }

    /// Run by the tests above in a copy of this binary, with the scenario
    /// they name; anywhere else it returns at once. It says what it saw on
    /// stdout, each line after `copy: `.
    #[test]
    fn copy_plays_its_scenario() {
        let Ok(scenario) = std::env::var(SCENARIO) else {
            return;
        };
        // The dispositions the app starts with, whatever this copy inherited.
        let ignoring = match scenario.as_str() {
            "int ignored" => Some(libc::SIGINT),
            "hup ignored" => Some(libc::SIGHUP),
            _ => None,
        };
        for signal in QUIT {
            act(
                signal,
                if ignoring == Some(signal) {
                    libc::SIG_IGN
                } else {
                    libc::SIG_DFL
                },
            )
            .expect("a disposition");
        }
        // The quit says what the other signals do at the moment it is
        // asked, on the thread that asks it.
        let (asked, quits) = mpsc::channel();
        route(move |signal| {
            let others: Vec<String> = QUIT
                .into_iter()
                .filter(|&other| other != signal)
                .map(|other| format!("{other} {}", does(other)))
                .collect();
            asked
                .send(format!("quit {signal}, {}", others.join(", ")))
                .expect("the copy listens")
        })
        .expect("routed");
        let send = |signal| {
            // SAFETY: kill(2) on this process: sent to the process, as
            // `kill` and launchd send theirs.
            assert_eq!(unsafe { libc::kill(libc::getpid(), signal) }, 0);
        };
        let quit = || {
            let quit = quits
                .recv_timeout(Duration::from_secs(10))
                .expect("a quit asked");
            println!("copy: {quit}");
        };
        let outlive = |after| {
            // SAFETY: raise(3) on this thread, which takes it before raise
            // returns — apart from any signal before it still on its way.
            assert_eq!(unsafe { libc::raise(after) }, 0);
            // Ended by now when the signal after the quit has its default
            // action, and so has the one before it, if still on its way.
            thread::sleep(Duration::from_millis(200));
            println!("copy: outlived {after}");
        };
        match scenario.as_str() {
            "term, then int" => {
                send(libc::SIGTERM);
                quit();
                outlive(libc::SIGINT);
            }
            "int, then int" => {
                send(libc::SIGINT);
                quit();
                outlive(libc::SIGINT);
            }
            "hup, then hup" => {
                send(libc::SIGHUP);
                quit();
                outlive(libc::SIGHUP);
            }
            "int ignored" => {
                send(libc::SIGINT);
                send(libc::SIGTERM);
                quit();
                outlive(libc::SIGINT);
            }
            "hup ignored" => {
                send(libc::SIGHUP);
                send(libc::SIGTERM);
                quit();
                outlive(libc::SIGHUP);
            }
            "term held" => {
                // Every thread blocks it: it waits, the quit is asked.
                send(libc::SIGTERM);
                quit();
                println!("copy: held 15 {}", does(libc::SIGTERM));
                // sigprocmask(2) on macOS lets it into every thread; the one
                // it waits on takes it the next time it runs, before the
                // copy exits.
                let term = set(&[libc::SIGTERM]);
                // SAFETY: `term` is valid for the call; the old mask is not
                // asked for.
                assert_eq!(
                    unsafe { libc::sigprocmask(libc::SIG_UNBLOCK, &term, ptr::null_mut()) },
                    0
                );
            }
            "term in a read" => {
                // The read end stays here, open whatever the reader's read
                // does, so the byte for it is always written.
                let (from, mut into) = io::pipe().expect("a pipe");
                let from_fd = from.as_raw_fd();
                let (reads, reading) = mpsc::channel();
                let reader = thread::spawn(move || {
                    // The one thread SIGTERM may land in.
                    let term = set(&[libc::SIGTERM]);
                    // SAFETY: `term` is valid for the call; the old mask is
                    // not asked for.
                    assert_eq!(
                        unsafe { libc::pthread_sigmask(libc::SIG_UNBLOCK, &term, ptr::null_mut()) },
                        0
                    );
                    // SAFETY: pthread_self is this thread, which runs.
                    reads
                        .send(unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) })
                        .expect("the copy listens");
                    let mut byte = 0u8;
                    // SAFETY: room for one byte, valid for the call. read(2)
                    // itself, which hands an EINTR back as it is.
                    let read = unsafe { libc::read(from_fd, (&mut byte as *mut u8).cast(), 1) };
                    match read {
                        1 => "read 1 byte".to_string(),
                        _ => format!("read failed: {}", io::Error::last_os_error()),
                    }
                });
                let reader_thread = reading.recv().expect("the reader runs");
                // Sent once the reader waits in its read: nothing else it
                // does after it has said it runs waits.
                let since = Instant::now();
                while !waits(reader_thread) {
                    assert!(
                        since.elapsed() < Duration::from_secs(10),
                        "the reader never waits"
                    );
                    thread::sleep(Duration::from_millis(1));
                }
                send(libc::SIGTERM);
                quit();
                into.write_all(b"x").expect("a byte for the reader");
                println!("copy: {}", reader.join().expect("the reader ends"));
                drop(from);
            }
            other => panic!("no scenario {other}"),
        }
    }
}
