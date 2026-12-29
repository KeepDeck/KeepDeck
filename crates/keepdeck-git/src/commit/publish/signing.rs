//! Only the native host can authorize a public identity and a specific agent.
//! No signing process runs in the checkout or under an index lock.
use super::{input, Candidate, Checkout, Error, Plan};
use crate::{
    cmd, guard, index,
    trusted::{self, Scratch},
};
use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use Error::{Changed, Signing, Unsupported};

pub struct SigningKey {
    public: String,
    socket: PathBuf,
    identity: (u64, u64),
}

fn socket_id(path: &Path) -> Result<(u64, u64), Error> {
    let meta = path.symlink_metadata().map_err(|_| Signing)?;
    if !meta.file_type().is_socket() {
        return Err(Signing);
    }
    Ok((meta.dev(), meta.ino()))
}

fn public_key(line: &str) -> Result<String, Error> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    if line.len() > 4096 || line.contains(['\n', '\r', '\0']) {
        return Err(Signing);
    }
    let mut fields = line.split_ascii_whitespace();
    if fields.next() != Some("ssh-ed25519") {
        return Err(Signing);
    }
    let data = fields.next().ok_or(Signing)?;
    if data.len() != 68
        || !data
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
    {
        return Err(Signing);
    }
    // Discard comments. Only ssh-keygen can validate the actual key.
    Ok(format!("ssh-ed25519 {data}"))
}

impl SigningKey {
    /// Only the standard OpenSSH fingerprint leaves the native approval.
    pub fn fingerprint(&self) -> Result<String, Error> {
        let cancelled = AtomicBool::new(false);
        let scratch = Scratch::new(40, &cancelled)?;
        let mut signer = scratch.signer();
        signer.args(["-l", "-E", "sha256", "-f", "-"]);
        let output = trusted::run(
            signer,
            input(format!("{}\n", self.public).as_bytes())?,
            1024,
            &cancelled,
        )?;
        let text = std::str::from_utf8(&output).map_err(|_| Signing)?;
        let mut fields = text.split_ascii_whitespace();
        if fields.next() != Some("256") || !text.ends_with("(ED25519)\n") {
            return Err(Signing);
        }
        let hash = fields
            .next()
            .and_then(|field| field.strip_prefix("SHA256:"))
            .ok_or(Signing)?;
        if hash.len() != 43
            || !hash
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        {
            return Err(Signing);
        }
        Ok(format!("SHA256:{hash}"))
    }

    pub fn new(public: &str, agent_socket: &Path) -> Result<Self, Error> {
        if !agent_socket.is_absolute() {
            return Err(Signing);
        }
        let socket = agent_socket.canonicalize().map_err(|_| Signing)?;
        let identity = socket_id(&socket)?;
        Ok(Self {
            public: public_key(public)?,
            socket,
            identity,
        })
    }

    fn verify(&self) -> Result<(), Error> {
        if socket_id(&self.socket)? != self.identity {
            return Err(Changed);
        }
        Ok(())
    }
}

#[derive(Eq, PartialEq)]
pub(super) struct Policy {
    required: bool,
    explicit_format: bool,
    explicit_key: bool,
}

impl Policy {
    pub(super) fn read(root: &Path, required: bool, key: &SigningKey) -> Result<Self, Error> {
        key.verify()?;
        let setting = |name| -> Result<Option<Vec<u8>>, Error> {
            let (git, _) = guard::command(root, &["config", "--includes", "-z", "--get", name]);
            let found = cmd::lookup(git, Vec::new(), 16 * 1024, &AtomicBool::new(false), "")?;
            found
                .map(|mut value| {
                    if value.truncated || value.bytes.pop() != Some(0) {
                        return Err(Unsupported);
                    }
                    Ok(value.bytes)
                })
                .transpose()
        };
        let explicit_format = match setting("gpg.format")?.as_deref() {
            Some(b"ssh") => true,
            None if !required => false,
            _ => return Err(Unsupported),
        };
        let configured = setting("user.signingKey")?;
        if let Some(raw) = &configured {
            let line = std::str::from_utf8(raw).map_err(|_| Signing)?;
            if public_key(line.strip_prefix("key::").unwrap_or(line))? != key.public {
                return Err(Signing);
            }
        }
        Ok(Self {
            required,
            explicit_format,
            explicit_key: configured.is_some(),
        })
    }
}

pub(super) struct Signed {
    oid: String,
    bytes: Vec<u8>,
}

pub(super) fn check(cancelled: &AtomicBool) -> Result<(), Error> {
    if cancelled.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

impl From<trusted::Error> for Error {
    fn from(value: trusted::Error) -> Self {
        match value {
            trusted::Error::Cancelled => Error::Cancelled,
            _ => Signing,
        }
    }
}

fn copy_object(
    scratch: &Scratch,
    kind: &str,
    oid: &str,
    bytes: &[u8],
    cancelled: &AtomicBool,
) -> Result<(), Error> {
    let mut git = scratch.git();
    git.args(["hash-object", "-w", "-t", kind, "--stdin"]);
    let copied = index::parse_oid(trusted::run(git, input(bytes)?, 65, cancelled)?)?;
    if copied != oid {
        return Err(Changed);
    }
    Ok(())
}

impl Candidate {
    /// Called only on confirmation, on a supervised worker before guarded publication.
    pub fn sign(mut self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<Self, Error> {
        check(cancelled)?;
        if self.signed.is_some() || self.plan.signing.is_none() {
            return Err(Signing);
        }
        self.verify(checkout)?;
        let scratch = Scratch::new(self.plan.tree.len(), cancelled)?;
        let plan = &self.plan;
        // Only commit-tree's immediate inputs are needed in the private store.
        // Transfer their bounded raw bytes, never borrow a live object directory.
        let tree = index::Edit::new(&plan.base, &mut self.inputs, false)?.tree_bytes(&plan.tree)?;
        copy_object(&scratch, "tree", &plan.tree, &tree, cancelled)?;
        for parent in plan.parents() {
            check(cancelled)?;
            let raw = guard::read(
                &plan.base.layout.root,
                &["cat-file", "commit", parent],
                guard::TEXT_MAX_BYTES,
            )?;
            if raw.truncated {
                return Err(Unsupported);
            }
            copy_object(&scratch, "commit", parent, &raw.bytes, cancelled)?;
        }
        self.verify(checkout)?;
        check(cancelled)?;
        self.signed = Some(self.plan.sign_object(&scratch, cancelled)?);
        check(cancelled)?;
        Ok(self)
    }
}

impl Plan {
    fn sign_object(&self, scratch: &Scratch, cancelled: &AtomicBool) -> Result<Signed, Error> {
        let (key, _) = self.signing.as_ref().ok_or(Signing)?;
        fs::write(
            scratch.root().join("approved.pub"),
            format!("{}\n", key.public),
        )?;
        let mut git = scratch.git();
        git.args([
            "-c",
            "gpg.format=ssh",
            "-c",
            "gpg.ssh.program=/usr/bin/ssh-keygen",
            "-c",
            "user.signingKey=./approved.pub",
        ])
        .env("SSH_AUTH_SOCK", &key.socket)
        .env("SSH_ASKPASS_REQUIRE", "never");
        self.commit_tree(&mut git, true);
        key.verify()?;
        let oid = index::parse_oid(trusted::run(
            git,
            input(self.message.as_bytes())?,
            65,
            cancelled,
        )?)?;
        let mut read = scratch.git();
        read.args(["cat-file", "commit", &oid]);
        let bytes = trusted::run(read, Stdio::null(), guard::TEXT_MAX_BYTES, cancelled)?;
        let expected = self.contents()?;
        let signature = signature(&bytes, &expected, self.tree.len())?;
        fs::write(scratch.root().join("signature"), signature)?;
        fs::write(
            scratch.root().join("allowed"),
            format!("approved {}\n", key.public),
        )?;
        let mut verify = scratch.signer();
        verify.args([
            "-Y",
            "verify",
            "-f",
            "allowed",
            "-I",
            "approved",
            "-n",
            "git",
            "-s",
            "signature",
        ]);
        trusted::run(verify, input(&expected)?, 4096, cancelled)?;
        Ok(Signed { oid, bytes })
    }
}

// Allow exactly one signature header at the end of the approved metadata.
// Never locate the signature by searching the message for a sentinel.
fn signature(signed: &[u8], expected: &[u8], width: usize) -> Result<Vec<u8>, Error> {
    let end = expected
        .windows(2)
        .position(|w| w == b"\n\n")
        .ok_or(Signing)?
        + 1;
    let (headers, message) = expected.split_at(end);
    let prefix: &[u8] = if width == 64 {
        b"gpgsig-sha256 "
    } else {
        b"gpgsig "
    };
    let mut encoded = signed
        .strip_prefix(headers)
        .and_then(|b| b.strip_suffix(message))
        .and_then(|b| b.strip_prefix(prefix))
        .ok_or(Signing)?;
    let mut signature = Vec::new();
    while !encoded.is_empty() {
        let line = encoded.iter().position(|b| *b == b'\n').ok_or(Signing)? + 1;
        signature.extend_from_slice(&encoded[..line]);
        encoded = &encoded[line..];
        if !encoded.is_empty() {
            encoded = encoded.strip_prefix(b" ").ok_or(Signing)?;
        }
    }
    Ok(signature)
}

impl Signed {
    pub(super) fn import(&self, plan: &Plan, cancelled: &AtomicBool) -> Result<String, Error> {
        let (git, _) = guard::command(
            &plan.base.layout.root,
            &["hash-object", "-w", "-t", "commit", "--stdin"],
        );
        let out = cmd::run_interruptible(
            git,
            input(&self.bytes)?,
            vec![],
            Some(65),
            Some(cmd::GIT_TIMEOUT),
            Some(cancelled),
        );
        check(cancelled)?;
        let out = out?;
        if out.truncated
            || index::parse_oid(out.bytes)? != self.oid
            || plan.base.oid.as_ref() == Some(&self.oid)
        {
            return Err(Changed);
        }
        Ok(self.oid.clone())
    }
}
