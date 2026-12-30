//! Git owns the locks between prepare and commit. Dropping a prepared
//! transaction requests abort. A missing commit reply is inconclusive.
use crate::{
    checkout::Checkout,
    cmd,
    guard::{self, Frozen},
};
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const STOP_GRACE: Duration = Duration::from_millis(500);

pub(crate) struct Transaction {
    child: keepdeck_proc::Helper,
    committed: mpsc::Receiver<bool>,
    // Drain both streams through the final commit or abort handshake.
    _stderr: cmd::StderrDrain,
}

#[derive(Debug)]
pub(crate) enum Error {
    Refused,
    Unavailable,
    Timeout,
    Unsupported,
}

/// Run a no-deref transaction against the approved direct refs. Git may
/// accept a symref resolving to the expected OID at prepare, so the caller
/// rechecks the exact ref types under the real locks before commit.
pub(crate) fn write_checked<E: From<Error>>(
    checkout: &Checkout,
    edits: String,
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), E>,
) -> Result<bool, E> {
    let config = Frozen::for_update(checkout.layout()).map_err(|_| Error::Unsupported)?;
    write_frozen(checkout, &config, edits, deadline, verify)
}

pub(crate) fn write_frozen<E: From<Error>>(
    checkout: &Checkout,
    config: &Frozen,
    edits: String,
    deadline: Instant,
    verify: impl FnOnce() -> Result<(), E>,
) -> Result<bool, E> {
    use Error::*;
    let (mut git, _) = guard::command(
        checkout.selected(),
        &["update-ref", "--no-deref", "--stdin"],
    );
    config.configure(&mut git, checkout.layout());
    if Instant::now() >= deadline {
        return Err(Timeout.into());
    }
    let mut tx = Transaction::prepare(git, edits, deadline)?;
    verify()?;
    config.verify().map_err(|_| Refused)?;
    if !tx.held().map_err(|_| Unavailable)? {
        return Err(Refused.into());
    }
    if Instant::now() >= deadline {
        return Err(Timeout.into());
    }
    Ok(tx.commit(deadline))
}

impl Transaction {
    /// The caller supplies a guarded update-ref --stdin and validated edits
    /// (one per line). Keep its configuration alive until the process exits.
    pub(crate) fn prepare(git: Command, edits: String, deadline: Instant) -> Result<Self, Error> {
        use Error::*;
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        let (mut child, _stderr) = cmd::spawn(git, Stdio::piped()).map_err(|_| Unavailable)?;
        let mut stdin = child.stdin.take().ok_or(Unavailable)?;
        let mut stdout = child.stdout.take().ok_or(Unavailable)?;
        let (ready, prepared) = mpsc::channel();
        let (reply, committed) = mpsc::channel();
        let mut transaction = Self {
            child,
            committed,
            _stderr,
        };
        // A batch can exceed the pipe capacity. Keep its writes inside the
        // deadline even if Git stops consuming input before prepare.
        std::thread::spawn(move || {
            const OK: &[u8] = b"start: ok\nprepare: ok\n";
            let mut answer = [0; OK.len()];
            let result = if writeln!(stdin, "start\n{edits}prepare").is_err() {
                Err(Unavailable)
            } else if stdout.read_exact(&mut answer).is_err() || answer != OK {
                Err(Refused)
            } else {
                Ok(stdin)
            };
            let success = result.is_ok();
            if ready.send(result).is_ok() && success {
                const COMMITTED: &[u8] = b"commit: ok\n";
                let mut answer = [0; COMMITTED.len()];
                let _ = reply.send(stdout.read_exact(&mut answer).is_ok() && answer == COMMITTED);
            }
            let _ = io::copy(&mut stdout, &mut io::sink());
        });
        let input = prepared
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => Timeout,
                mpsc::RecvTimeoutError::Disconnected => Unavailable,
            })??;
        transaction.child.stdin = Some(input);
        if Instant::now() >= deadline {
            return Err(Timeout);
        }
        Ok(transaction)
    }

    pub(crate) fn held(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_none())
    }

    /// False means the caller must observe the refs before drawing any
    /// conclusion. Never retry a write on the strength of a lost reply.
    pub(crate) fn commit(mut self, deadline: Instant) -> bool {
        // Keep stdin here for Drop to abort if verification used up the
        // remaining time. Once sent, the commit outcome can be uncertain.
        if Instant::now() >= deadline {
            return false;
        }
        let Some(mut input) = self.child.stdin.take() else {
            return false;
        };
        let sent = input.write_all(b"commit\n").is_ok();
        drop(input);
        sent && self
            .committed
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            == Ok(true)
            && self.child.wait_until(deadline).is_some_and(|s| s.success())
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = writeln!(stdin, "abort");
            drop(stdin);
            if self.child.wait_until(Instant::now() + STOP_GRACE).is_some() {
                return;
            }
        }
        if matches!(self.child.try_wait(), Ok(Some(_))) {
            return;
        }
        // During prepare the worker still owns stdin. Git may already
        // hold some locks while waiting for another. Let Git's signal
        // handler remove only its own locks before escalating.
        self.child.terminate_tree();
        if self.child.wait_until(Instant::now() + STOP_GRACE).is_none() {
            self.child.kill_tree();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_prepare_reply_and_expired_commit_release_only_owned_locks() {
        use crate::support::git;
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git(repo, &["init", "-qb", "main"], b"");
        git(repo, &["commit", "--allow-empty", "-qm", "root"], b"");
        let oid = git(repo, &["rev-parse", "HEAD"], b"");
        let tags = repo.join(".git/refs/tags");
        fs::create_dir_all(&tags).unwrap();
        let foreign = tags.join("foreign.lock");
        fs::write(&foreign, b"another writer").unwrap();
        let prepare = || {
            let (command, _) = guard::command(repo, &["update-ref", "--stdin"]);
            let edits = format!("create refs/tags/a {oid}\ncreate refs/tags/b {oid}\n");
            let tx = Transaction::prepare(command, edits, Instant::now() + cmd::GIT_TIMEOUT).unwrap();
            assert!(tags.join("a.lock").exists() && tags.join("b.lock").exists());
            tx
        };
        let unchanged = || {
            for name in ["a", "b", "a.lock", "b.lock"] {
                assert!(!tags.join(name).exists(), "{name}");
            }
            assert_eq!(fs::read(&foreign).unwrap(), b"another writer");
        };

        // Hold the writer open as the worker does until delivery of the
        // prepare reply. No abort or EOF is available on this path.
        let mut tx = prepare();
        let writer = tx.child.stdin.take().unwrap();
        drop(tx);
        unchanged();
        drop(writer);

        assert!(!prepare().commit(Instant::now()));
        unchanged();
    }

    #[test]
    fn stalled_reader_cannot_hold_a_large_batch_past_prepare_timeout() {
        let mut stalled = Command::new("/bin/sleep");
        stalled.env_clear().arg("20");
        let edits = "verify refs/heads/a\n".repeat(65536);
        let deadline = Instant::now() + Duration::from_millis(100);
        assert!(matches!(
            Transaction::prepare(stalled, edits, deadline),
            Err(Error::Timeout)
        ));
    }

    #[test]
    fn losing_the_last_reply_cannot_prove_that_git_did_not_commit() {
        let dir = tempfile::tempdir().unwrap();
        let mut git = Command::new("/bin/sh");
        git.current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .arg("-ec")
            .arg(
                r#"
                git init --bare --object-format=sha1 --template= -q .
                git mktree </dev/null >/dev/null
                git update-ref --stdin | {
                    read -r start
                    read -r prepared
                    printf '%s\n' "$start" "$prepared"
                    cat >/dev/null
                }
            "#,
            );
        let oid = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
        let edits = format!("create refs/tags/saved {oid}\n");
        let deadline = Instant::now() + cmd::GIT_TIMEOUT;
        let tx = Transaction::prepare(git, edits, deadline).unwrap();
        assert!(!tx.commit(deadline));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("refs/tags/saved"))
                .unwrap()
                .trim(),
            oid
        );
    }
}
