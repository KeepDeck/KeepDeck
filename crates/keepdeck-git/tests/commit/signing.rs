use super::{executable, fs, git, index, staged, version, AtomicBool, Checkout, Error, Path};
use keepdeck_git::commit::{prepare_signed, Candidate, SigningKey};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;

struct Agent {
    process: keepdeck_proc::Helper,
    home: tempfile::TempDir,
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.process.kill_tree();
        let _ = self.process.wait();
    }
}

fn program(home: &Path, binary: &str) -> Command {
    let mut command = Command::new(binary);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TMPDIR", home)
        .current_dir(home)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

impl Agent {
    fn start() -> Self {
        // Keep the socket below the platform's pathname limit. Never inherit
        // SSH_AUTH_SOCK or access the developer's keychain or login agent.
        let home = tempfile::tempdir_in("/tmp").unwrap();
        let process = keepdeck_proc::spawn(
            program(home.path(), "/usr/bin/ssh-agent")
                .args(["-D", "-a"])
                .arg(home.path().join("socket"))
                .stdout(Stdio::piped()),
        )
        .unwrap();
        let mut agent = Self { process, home };
        let mut ready = String::new();
        BufReader::new(agent.process.stdout.take().unwrap())
            .read_line(&mut ready)
            .unwrap();
        assert!(ready.starts_with("SSH_AUTH_SOCK"));
        agent
    }

    fn key(&self, name: &str, load: bool) -> String {
        let home = self.home.path();
        assert!(program(home, "/usr/bin/ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", name])
            .status()
            .unwrap()
            .success());
        if load {
            assert!(program(home, "/usr/bin/ssh-add")
                .env("SSH_AUTH_SOCK", home.join("socket"))
                .arg(name)
                .status()
                .unwrap()
                .success());
        }
        fs::remove_file(home.join(name)).unwrap();
        fs::read_to_string(home.join(format!("{name}.pub")))
            .unwrap()
            .trim()
            .to_owned()
    }

    fn candidate(
        &self,
        checkout: &Checkout,
        public: &str,
        amend: bool,
    ) -> Result<Candidate, Error> {
        let key = SigningKey::new(public, &self.home.path().join("socket"))?;
        prepare_signed(
            checkout,
            &version(checkout),
            "message\n\ngpgsig literal",
            amend,
            key,
        )
    }
}

#[test]
fn signed_commit_and_amend_verify_with_the_selected_key_outside_the_live_configuration() {
    let agent = Agent::start();
    let public = agent.key("selected", true);
    let socket = agent.home.path().join("socket");
    let key = SigningKey::new(&format!("{public} private-comment"), &socket).unwrap();
    let listed = program(agent.home.path(), "/usr/bin/ssh-add")
        .env("SSH_AUTH_SOCK", socket)
        .args(["-l", "-E", "sha256"])
        .output()
        .unwrap();
    assert!(listed.status.success());
    let identity = std::str::from_utf8(&listed.stdout)
        .unwrap()
        .split_ascii_whitespace()
        .nth(1)
        .unwrap();
    assert_eq!(key.fingerprint().unwrap(), identity);
    let (dir, checkout) = staged();
    let root = dir.path();
    executable(&root.join("hostile"));
    git(root, &["config", "gpg.ssh.program", "./hostile"], b"");
    git(
        root,
        &["config", "gpg.ssh.defaultKeyCommand", "./hostile"],
        b"",
    );
    let signers = agent.home.path().join("allowed");
    fs::write(&signers, format!("test {public}\n")).unwrap();
    let cancelled = AtomicBool::new(false);
    let mut previous = None;
    for (n, amend) in [false, false, true].into_iter().enumerate() {
        if n == 1 {
            git(root, &["config", "gpg.format", "ssh"], b"");
            git(root, &["config", "commit.gpgSign", "true"], b"");
            git(
                root,
                &["config", "user.signingKey", &format!("key::{public}")],
                b"",
            );
        }
        fs::write(root.join("file"), n.to_string()).unwrap();
        git(root, &["add", "file"], b"");
        let before = index::evidence(&checkout).unwrap();
        let approved = agent
            .candidate(&checkout, &public, amend)
            .unwrap()
            .into_approval()
            .unwrap();
        let signed = approved
            .resume(&checkout)
            .unwrap()
            .sign(&checkout, &cancelled)
            .unwrap();
        assert!(!root.join(".git/index.lock").exists());
        assert_eq!(index::evidence(&checkout).unwrap(), before);
        let mut recorded = None;
        let oid = signed
            .apply_cancellable(&checkout, &cancelled, |facts| {
                assert_eq!(facts.before, before);
                recorded = Some(facts.oid);
                Ok(())
            })
            .unwrap();
        assert_eq!(recorded.as_ref(), Some(&oid));
        git(
            root,
            &[
                "-c",
                "gpg.ssh.program=/usr/bin/ssh-keygen",
                "-c",
                &format!("gpg.ssh.allowedSignersFile={}", signers.display()),
                "verify-commit",
                &oid,
            ],
            b"",
        );
        assert_eq!(git(root, &["show", "HEAD:file"], b""), n.to_string());
        assert_eq!(
            git(root, &["log", "-1", "--format=%B"], b""),
            "message\n\ngpgsig literal"
        );
        if n == 0 {
            previous = Some(oid);
        } else {
            assert_eq!(
                git(root, &["rev-parse", "HEAD^"], b""),
                *previous.as_ref().unwrap()
            );
        }
        assert!(!root.join("ran").exists());
    }
}

#[test]
fn no_key_policy_change_and_cancellation_never_publish_an_unsigned_fallback() {
    let agent = Agent::start();
    let public = agent.key("selected", true);
    let absent = agent.key("unavailable", false);
    let (dir, checkout) = staged();
    let root = dir.path();
    let candidate = || agent.candidate(&checkout, &public, false);
    let before = index::evidence(&checkout).unwrap();
    let cancelled = AtomicBool::new(false);
    assert_eq!(
        candidate().unwrap().apply(&checkout, |_| panic!()),
        Err(Error::Signing)
    );
    let unavailable = agent.candidate(&checkout, &absent, false).unwrap();
    assert!(matches!(
        unavailable.sign(&checkout, &cancelled),
        Err(Error::Signing)
    ));
    assert!(matches!(
        candidate().unwrap().sign(&checkout, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    git(root, &["config", "commit.gpgSign", "true"], b"");
    assert!(matches!(candidate(), Err(Error::Unsupported)));
    git(root, &["config", "gpg.format", "ssh"], b"");
    git(root, &["config", "include.path", "policy"], b"");
    let policy = root.join(".git/policy");
    let signed = candidate().unwrap().sign(&checkout, &cancelled).unwrap();
    fs::write(&policy, format!("[user]\n signingKey = key::{absent}\n")).unwrap();
    assert_eq!(signed.apply(&checkout, |_| panic!()), Err(Error::Signing));
    fs::write(&policy, "[user]\n signingKey = /private/forbidden\n").unwrap();
    assert!(matches!(candidate(), Err(Error::Signing)));
    fs::remove_file(policy).unwrap();
    let signed = candidate().unwrap().sign(&checkout, &cancelled).unwrap();
    let result = signed.apply_cancellable(&checkout, &cancelled, |_| {
        cancelled.store(true, Ordering::Release);
        Ok(())
    });
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(index::evidence(&checkout).unwrap(), before);
    assert!(!root.join(".git/index.lock").exists());
    assert!(!root.join(".git/refs/heads/main.lock").exists());
}
