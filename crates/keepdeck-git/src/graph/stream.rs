use super::{record, Cursor, Error, Selection, Shared, QUEUE};
use crate::{
    cmd::{self, StderrDrain, GIT_TIMEOUT},
    GitError,
};
use keepdeck_proc::Helper;
use std::io::{BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn start(
    command: Command,
    args: Vec<String>,
    input: Vec<u8>,
    width: usize,
    selection: Option<Selection>,
) -> Result<Cursor, Error> {
    let (mut child, stderr) = cmd::spawn(command, Stdio::piped())?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let cursor = Cursor {
        shared: Arc::default(),
    };
    let shared = cursor.shared.clone();
    thread::Builder::new()
        .spawn(move || {
            let result = thread::scope(|scope| {
                let writer = scope.spawn(move || stdin.write_all(&input));
                scope.spawn(|| {
                    let output = produce(&shared, stdout, width, selection);
                    shared.state.lock().unwrap().output = Some(output);
                    shared.changed.notify_all();
                });
                // The helper belongs exclusively to this thread. Release its
                // process group before joining either potentially blocked pipe.
                supervise(&shared, child, args, stderr)?;
                writer.join().unwrap().map_err(GitError::Spawn)?;
                Ok(())
            });
            shared.state.lock().unwrap().end = Some(result);
            shared.changed.notify_all();
        })
        .map_err(GitError::Spawn)?;
    Ok(cursor)
}

fn produce(
    shared: &Shared,
    stdout: impl Read,
    width: usize,
    mut selection: Option<Selection>,
) -> Result<(), Error> {
    let mut input = BufReader::new(stdout);
    while let Some(row) = record::read(&mut input, width)? {
        let matched = match &mut selection {
            None => true,
            Some(Selection::Sha(prefix)) => row.commit.sha.starts_with(prefix.as_str()),
            Some(Selection::Text(query)) => query.matches(&mut input, &row.commit.sha)?,
        };
        let state = shared.state.lock().unwrap();
        let mut state = shared
            .changed
            .wait_while(state, |s| !s.cancelled && s.rows.len() == QUEUE)
            .unwrap();
        if state.cancelled {
            return Err(Error::Cancelled);
        }
        if !matched {
            continue;
        }
        state.rows.push_back(row);
        shared.changed.notify_all();
    }
    Ok(())
}

pub(super) fn timeout(args: Vec<String>, started: Instant) -> Error {
    Error::Git(GitError::Timeout {
        args,
        after: started.elapsed(),
    })
}

fn stop(mut child: Helper) {
    child.terminate_tree();
    if child
        .wait_until(Instant::now() + Duration::from_millis(100))
        .is_none()
    {
        child.kill_tree();
        let _ = child.wait();
    }
}

fn supervise(
    shared: &Shared,
    mut child: Helper,
    args: Vec<String>,
    stderr: StderrDrain,
) -> Result<(), Error> {
    let state = shared.state.lock().unwrap();
    let mut state = shared
        .changed
        .wait_while(state, |s| !s.cancelled && s.output.is_none())
        .unwrap();
    let output = if state.cancelled {
        Err(Error::Cancelled)
    } else {
        state.output.take().unwrap()
    };
    drop(state);
    // An interrupted record may be the result of a Git failure. Prefer
    // the actual exit status. For a parser rejection Git may still be writing.
    if !matches!(output, Ok(()) | Err(Error::Incomplete)) {
        stop(child);
        return output;
    }
    let started = Instant::now();
    loop {
        if shared.state.lock().unwrap().cancelled {
            stop(child);
            return Err(Error::Cancelled);
        }
        if started.elapsed() >= GIT_TIMEOUT {
            stop(child);
            return Err(timeout(args, started));
        }
        if let Some(status) = child.wait_until(Instant::now() + Duration::from_millis(20)) {
            drop(child);
            if !status.success() {
                return Err(Error::Git(GitError::Command {
                    args,
                    status: status.code(),
                    stderr: stderr.finish(),
                }));
            }
            return output;
        }
    }
}
