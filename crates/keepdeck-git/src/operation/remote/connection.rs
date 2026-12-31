//! A contact is a local preview. Inspection, fetch and push use the approved
//! endpoint only from an isolated bare repository.
pub mod fetch;
mod available;
pub use available::Available;
pub(crate) mod objects;
pub mod push;
use super::{config, root_with_cancel, Settings};
use crate::{
    checkout::Checkout,
    operation,
    trusted::{self, Agent, Scratch},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Fetch,
    Push,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Anonymous,
    SystemCredentials,
    SshAgent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Changed,
    PruneHead,
    Unsupported,
    Credentials,
    Cancelled,
    Limit,
    Timeout,
    Unavailable,
    Failed,
}

/// Enumerate the union of the given histories minus the excluded histories.
/// Return no partial set if there are more than `limit` commits.
pub fn commit_ids<'a>(
    checkout: &Checkout,
    tips: impl Iterator<Item = &'a str>,
    exclude: impl Iterator<Item = &'a str>,
    limit: usize,
    deadline: std::time::Instant,
) -> Result<Option<Vec<String>>, Error> {
    use std::fmt::Write;
    use Error::*;

    let mut tips = tips.peekable();
    let width = tips.peek().ok_or(Unsupported)?.len();
    let mut input = String::new();
    for (prefix, oid) in tips.map(|id| ("", id)).chain(exclude.map(|id| ("^", id))) {
        operation::oid(oid.as_bytes(), width).ok_or(Unsupported)?;
        writeln!(input, "{prefix}{oid}").map_err(|_| Unavailable)?;
        if input.len() > 1024 * 1024 {
            return Err(Limit);
        }
    }
    let count = limit.checked_add(1).ok_or(Limit)?;
    let (git, _) = crate::guard::command(
        checkout.selected(),
        &["rev-list", &format!("--max-count={count}"), "--stdin"],
    );
    let data = trusted::run_until(
        git,
        objects::input(input.as_bytes())?,
        count.checked_mul(width + 1).ok_or(Limit)?,
        &AtomicBool::new(false),
        deadline,
    )?;
    let ids = data
        .split_inclusive(|&byte| byte == b'\n')
        .map(|line| operation::oid(line.strip_suffix(b"\n").ok_or(Failed)?, width).ok_or(Failed))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((ids.len() <= limit).then_some(ids))
}

impl From<trusted::Error> for Error {
    fn from(value: trusted::Error) -> Self {
        match value {
            trusted::Error::Cancelled => Self::Cancelled,
            trusted::Error::Timeout => Self::Timeout,
            trusted::Error::TooLarge => Self::Limit,
            trusted::Error::Unavailable => Self::Unavailable,
            trusted::Error::Failed => Self::Failed,
        }
    }
}

impl From<super::Error> for Error {
    fn from(value: super::Error) -> Self {
        match value {
            super::Error::Changed => Self::Changed,
            super::Error::Busy | super::Error::Unavailable => Self::Unavailable,
            _ => Self::Unsupported,
        }
    }
}

// Neither the URL nor the agent path is Debug or serializable.
#[derive(Eq, PartialEq)]
pub struct Contact {
    name: String,
    address: String,
    direction: Direction,
    access: Access,
    agent: Option<Agent>,
    width: usize,
}

#[cfg(target_os = "macos")]
const HELPER: &str = "/usr/bin/git credential-osxkeychain";
#[cfg(not(target_os = "macos"))]
const HELPER: &str = "/usr/lib/git-core/git-credential-libsecret";

fn https(git: &mut Command) {
    git.env("GIT_ALLOW_PROTOCOL", "https").args([
        "-c",
        "http.followRedirects=false",
        "-c",
        "http.sslVerify=true",
        "-c",
        "credential.useHttpPath=true",
        "-c",
        "credential.interactive=false",
    ]);
}

pub(crate) fn public_clone(scratch: &Scratch, address: &str) -> Option<Command> {
    if !address.starts_with("https://") || !config::valid_url(address) {
        return None;
    }
    let mut git = scratch.git();
    git.args(["-c", "credential.helper="]);
    https(&mut git);
    Some(git)
}

impl Contact {
    /// Resolve includes and rewrites without asking a helper for credentials.
    /// The agent socket can only be drawn from the host's own environment.
    pub fn plan(
        checkout: &Checkout,
        name: &str,
        direction: Direction,
        access: Access,
    ) -> Result<Self, Error> {
        Self::plan_with_cancel(checkout, name, direction, access, &AtomicBool::new(false))
    }

    pub fn plan_with_cancel(
        checkout: &Checkout,
        name: &str,
        direction: Direction,
        access: Access,
        cancelled: &AtomicBool,
    ) -> Result<Self, Error> {
        let result = Self::resolve(checkout, name, direction, access, cancelled);
        // Local probes translate interrupted commands to their usual read errors.
        if cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        result
    }

    fn resolve(
        checkout: &Checkout,
        name: &str,
        direction: Direction,
        access: Access,
        cancelled: &AtomicBool,
    ) -> Result<Self, Error> {
        root_with_cancel(checkout, Some(cancelled))?;
        let mut settings = Settings::read_with_cancel(checkout, cancelled)?;
        if direction == Direction::Fetch && !settings.fetched.contains(name) {
            return Err(Error::Unsupported);
        }
        let info = settings.remotes.remove(name).ok_or(Error::Changed)?;
        config::effective_with_cancel(checkout.selected(), &info, Some(cancelled))?;
        let address = match direction {
            Direction::Fetch => info.url,
            Direction::Push => info.push.or(info.url),
        }
        .ok_or(Error::Unsupported)?;
        Self::endpoint(checkout, info.name, address, direction, access, cancelled)
    }

    pub(super) fn endpoint(
        checkout: &Checkout,
        name: String,
        address: String,
        direction: Direction,
        access: Access,
        cancelled: &AtomicBool,
    ) -> Result<Self, Error> {
        let width = Self::width(checkout, cancelled)?;
        let contact = Self::bound(name, address, direction, access, width)?;
        root_with_cancel(checkout, Some(cancelled))?;
        Ok(contact)
    }

    fn width(checkout: &Checkout, cancelled: &AtomicBool) -> Result<usize, Error> {
        let (table, width) = operation::storage_with_cancel(checkout.selected(), Some(cancelled))
            .map_err(|_| Error::Unavailable)?;
        if table {
            return Err(Error::Unsupported);
        }
        Ok(width)
    }

    fn bound(
        name: String,
        address: String,
        direction: Direction,
        access: Access,
        width: usize,
    ) -> Result<Self, Error> {
        if !config::valid_url(&address) {
            return Err(Error::Unsupported);
        }
        let agent = match (address.starts_with("https://"), access) {
            (true, Access::Anonymous) => None,
            (true, Access::SystemCredentials) => {
                if !cfg!(target_os = "macos") && !Path::new(HELPER).is_file() {
                    return Err(Error::Credentials);
                }
                None
            }
            (false, Access::SshAgent) => {
                let socket = std::env::var_os("SSH_AUTH_SOCK").ok_or(Error::Credentials)?;
                Some(Agent::new(Path::new(&socket)).ok_or(Error::Credentials)?)
            }
            _ => return Err(Error::Unsupported),
        };
        Ok(Self {
            name,
            address,
            direction,
            access,
            agent,
            width,
        })
    }

    /// The remote parser accepts only conventional addresses without secrets.
    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn evidence(&self) -> String {
        Self::destination(self.direction, &self.address)
    }

    pub(super) fn destination(direction: Direction, address: &str) -> String {
        let mut hash = Sha256::new();
        hash.update(match direction {
            Direction::Fetch => b"fetch\0".as_slice(),
            Direction::Push => b"push\0".as_slice(),
        });
        hash.update(address.as_bytes());
        format!("{:x}", hash.finalize())
    }

    fn verify(&self, checkout: &Checkout, cancelled: &AtomicBool) -> Result<(), Error> {
        let current =
            Self::plan_with_cancel(checkout, &self.name, self.direction, self.access, cancelled)?;
        if &current != self {
            return Err(Error::Changed);
        }
        Ok(())
    }

    fn command(&self, scratch: &Scratch) -> Result<Command, Error> {
        let mut git = scratch.git();
        // Keep the address out of argv and out of the scratch config on disk.
        git.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "remote.peer.url")
            .env("GIT_CONFIG_VALUE_0", &self.address)
            .args(["-c", "credential.helper="]);
        match self.access {
            Access::Anonymous | Access::SystemCredentials => {
                https(&mut git);
                if self.access == Access::SystemCredentials {
                    // Git also requests store/erase. A failed operation must
                    // never edit the system keychain. No user-supplied shell text.
                    git.arg("-c").arg(format!(r#"credential.helper=!f() {{ if test "$1" = get; then {HELPER} get; fi; }}; f"#));
                }
            }
            Access::SshAgent => {
                let socket = self
                    .agent
                    .as_ref()
                    .and_then(Agent::verified)
                    .ok_or(Error::Changed)?;
                git.env("GIT_ALLOW_PROTOCOL","ssh")
                    .env("SSH_AUTH_SOCK",socket)
                    .env("SSH_ASKPASS_REQUIRE","never")
                    .env("GIT_SSH_VARIANT","ssh")
                    .env("GIT_SSH_COMMAND",concat!(
                        "/usr/bin/ssh -F /dev/null -oBatchMode=yes -oStrictHostKeyChecking=yes ",
                        "-oUpdateHostKeys=no -oIdentityFile=none -oPreferredAuthentications=publickey ",
                        "-oClearAllForwardings=yes -oForwardAgent=no -oConnectTimeout=10"
                    ));
            }
        }
        Ok(git)
    }

    /// A complete, capped advertisement. An absent entry is meaningful only on success.
    pub fn inspect(
        &self,
        checkout: &Checkout,
        cancelled: &AtomicBool,
    ) -> Result<BTreeMap<String, String>, Error> {
        self.inspect_with(checkout, cancelled, None, Self::command)
    }

    fn inspect_with(
        &self,
        checkout: &Checkout,
        cancelled: &AtomicBool,
        destination: Option<&str>,
        command: impl FnOnce(&Self, &Scratch) -> Result<Command, Error>,
    ) -> Result<BTreeMap<String, String>, Error> {
        if cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        self.verify(checkout, cancelled)?;
        let scratch = Scratch::new(self.width, cancelled)?;
        let result = advertise(command(self, &scratch)?, self.width, cancelled, destination)?;
        self.verify(checkout, cancelled)?;
        Ok(result)
    }
}

fn advertise(
    mut git: Command,
    width: usize,
    cancelled: &AtomicBool,
    destination: Option<&str>,
) -> Result<BTreeMap<String, String>, Error> {
    if destination.is_some() {
        // Ask for all advertised links, including users outside heads/tags.
        // Older peers may negotiate v0 and omit symbolic link information.
        git.args([
            "-c",
            "protocol.version=2",
            "ls-remote",
            "--symref",
            "--refs",
            "peer",
        ]);
    } else {
        git.args(["ls-remote", "--refs", "peer", "refs/heads/*", "refs/tags/*"]);
    }
    let bytes = trusted::run(git, Stdio::null(), 8 * 1024 * 1024, cancelled)?;
    parse(&bytes, width, destination)
}

// Git's ref_rev_parse_rules can expand even a fully qualified destination.
// Use the same alternatives when reviewing and when guarding a literal delete.
fn alternatives(reference: &str) -> [String; 5] {
    [
        format!("refs/{reference}"),
        format!("refs/tags/{reference}"),
        format!("refs/heads/{reference}"),
        format!("refs/remotes/{reference}"),
        format!("refs/remotes/{reference}/HEAD"),
    ]
}

fn parse(
    bytes: &[u8],
    width: usize,
    destination: Option<&str>,
) -> Result<BTreeMap<String, String>, Error> {
    let mut tips = BTreeMap::new();
    if bytes.is_empty() {
        return Ok(tips);
    }
    let aliases = destination.map(alternatives);
    let lines = bytes.strip_suffix(b"\n").ok_or(Error::Failed)?;
    for line in lines.split(|b| *b == b'\n') {
        let tab = line.iter().position(|b| *b == b'\t').ok_or(Error::Failed)?;
        let (oid, reference) = (&line[..tab], &line[tab + 1..]);
        if aliases
            .as_ref()
            .is_some_and(|names| names.iter().any(|name| reference == name.as_bytes()))
        {
            return Err(Error::Unsupported);
        }
        if let Some(full) = destination.map(str::as_bytes) {
            if reference != full && operation::branch::conflicts(reference, full) {
                return Err(Error::Unsupported);
            }
            if let Some(target) = oid.strip_prefix(b"ref: ") {
                if reference == full || operation::branch::conflicts(target, full) {
                    return Err(Error::Unsupported);
                }
                continue;
            }
        }
        let id = operation::oid(oid, width).ok_or(Error::Unsupported)?;
        // Git's patterns can also match a suffix under another namespace.
        if !(reference.starts_with(b"refs/heads/") || reference.starts_with(b"refs/tags/")) {
            continue;
        }
        if tips.len() >= 65536 {
            return Err(Error::Limit);
        }
        let reference = std::str::from_utf8(reference).map_err(|_| Error::Unsupported)?;
        if reference.len() > 4096
            || reference.chars().any(|c| c.is_control())
            || tips.insert(reference.to_owned(), id).is_some()
        {
            return Err(Error::Failed);
        }
    }
    Ok(tips)
}
#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    // Only the test can replace the approved endpoint with a private file transport.
    pub(in crate::operation::remote) fn peer(client: &Scratch, dir: &Path) -> Command {
        let mut git = client.git();
        git.env("GIT_ALLOW_PROTOCOL", "file")
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "remote.peer.url")
            .env("GIT_CONFIG_VALUE_0", format!("file://{}", dir.display()));
        git
    }

    fn contact(access: Access, agent: Option<Agent>) -> Contact {
        Contact {
            name: "origin".into(),
            address: "https://example.invalid/team/repo.git".into(),
            direction: Direction::Fetch,
            access,
            agent,
            width: 40,
        }
    }

    #[test]
    fn only_a_specific_transport_can_reach_the_endpoint() {
        let scratch = Scratch::new(40, &AtomicBool::new(false)).unwrap();
        let https = contact(Access::Anonymous, None);
        let git = https.command(&scratch).unwrap();
        let env = |git: &Command, key: &str| {
            git.get_envs()
                .find(|(k, _)| *k == key)
                .and_then(|(_, v)| v)
                .map(|v| v.to_string_lossy().into_owned())
        };
        assert_eq!(env(&git, "GIT_ALLOW_PROTOCOL").as_deref(), Some("https"));
        assert_eq!(
            env(&git, "GIT_CONFIG_VALUE_0").as_deref(),
            Some(https.address())
        );
        assert!(env(&git, "SSH_AUTH_SOCK").is_none());
        let args = git.get_args().collect::<Vec<_>>();
        assert!(args
            .iter()
            .all(|arg| !arg.to_string_lossy().contains("example.invalid")));
        assert!(args.iter().any(|arg| *arg == "http.followRedirects=false"));
        assert!(args.iter().any(|arg| *arg == "credential.helper="));
        let agent_dir = tempfile::tempdir_in("/tmp").unwrap();
        let socket = agent_dir.path().join("socket");
        let _first = UnixListener::bind(&socket).unwrap();
        let mut ssh = contact(Access::SshAgent, Agent::new(&socket));
        ssh.address = "git@example.invalid:repo.git".into();
        let git = ssh.command(&scratch).unwrap();
        assert_eq!(env(&git, "GIT_ALLOW_PROTOCOL").as_deref(), Some("ssh"));
        assert!(env(&git, "GIT_SSH_COMMAND")
            .unwrap()
            .contains("StrictHostKeyChecking=yes"));
        std::fs::remove_file(&socket).unwrap();
        let _second = UnixListener::bind(&socket).unwrap();
        assert!(matches!(ssh.command(&scratch), Err(Error::Changed)));
    }

    #[test]
    fn cancellation_during_address_verification_takes_priority_over_local_failures() {
        let dir = tempfile::tempdir().unwrap();
        crate::support::git(dir.path(), &["init", "-q"], b"");
        let checkout = Checkout::open(dir.path()).unwrap();
        let contact = contact(Access::Anonymous, None);
        let cancelled = AtomicBool::new(false);
        assert_eq!(contact.verify(&checkout, &cancelled), Err(Error::Unsupported));
        cancelled.store(true, Ordering::Release);
        assert_eq!(contact.verify(&checkout, &cancelled), Err(Error::Cancelled));
    }

    #[test]
    fn push_rejects_ambiguous_directory_spelling_and_symbolic_users() {
        let oid = "a".repeat(40);
        for namespace in ["refs/heads", "refs/tags"] {
            let name = format!("{namespace}/café/new");
            for row in [
                format!("{oid}\t{namespace}/CAFÉ/other"),
                format!("{oid}\t{namespace}/cafe\u{301}/other"),
                format!("{oid}\t{namespace}/cafe\u{301}/new"),
                format!("ref: {namespace}/cafe\u{301}/new\trefs/notes/alias"),
            ] {
                let bytes = format!("{row}\n");
                assert_eq!(parse(bytes.as_bytes(), 40, Some(&name)), Err(Error::Unsupported));
            }
            let sibling = format!("{oid}\t{namespace}/café/other\n");
            assert!(parse(sibling.as_bytes(), 40, Some(&name)).is_ok());
        }
    }

    #[test]
    fn filter_foreign_ref_bytes_without_hiding_branch_aliases() {
        let oid = "a".repeat(40);
        let mut bytes = format!("{oid}\trefs/heads/main\n{oid}\trefs/archive/").into_bytes();
        bytes.extend_from_slice(b"legacy-\xff/refs/heads/x\n");
        let tips = parse(&bytes, 40, None).unwrap();
        assert_eq!(tips.len(), 1);
        assert_eq!(tips["refs/heads/main"], oid);
        bytes.extend_from_slice(b"ref: refs/heads/main\trefs/archive/alias-\xff\n");
        assert_eq!(parse(&bytes, 40, Some("refs/heads/main")), Err(Error::Unsupported));

        let mut invalid = format!("{oid}\trefs/heads/").into_bytes();
        invalid.extend_from_slice(b"legacy-\xff\n");
        assert_eq!(parse(&invalid, 40, None), Err(Error::Unsupported));
    }

    #[test]
    fn local_peer_advertises_exact_names_and_an_empty_result_is_distinct_from_failure() {
        let cancelled = AtomicBool::new(false);
        for width in [40, 64] {
            let client = Scratch::new(width, &cancelled).unwrap();
            let server = Scratch::new(width, &cancelled).unwrap();
            let peer = || peer(&client, server.root());
            assert!(advertise(peer(), width, &cancelled, None)
                .unwrap()
                .is_empty());
            let mut make = server.git();
            make.args(["mktree"]);
            let tree = trusted::run(make, Stdio::null(), 65, &cancelled).unwrap();
            let tree = std::str::from_utf8(&tree).unwrap().trim();
            let mut make = server.git();
            make.args([
                "-c",
                "user.name=Local",
                "-c",
                "user.email=test@example.invalid",
                "commit-tree",
                tree,
                "-m",
                "base",
            ]);
            let id = trusted::run(make, Stdio::null(), 65, &cancelled).unwrap();
            let id = std::str::from_utf8(&id).unwrap().trim();
            for name in [
                "refs/heads/main",
                "refs/tags/main",
                "refs/heads/other/refs/heads/main",
                "refs/archive/refs/heads/main",
            ] {
                let mut write = server.git();
                write.args(["update-ref", name, id]);
                trusted::run(write, Stdio::null(), 128, &cancelled).unwrap();
            }
            let refs = advertise(peer(), width, &cancelled, None).unwrap();
            assert_eq!(refs.len(), 3);
            assert_eq!(refs["refs/heads/main"], id);
            assert_eq!(refs["refs/tags/main"], id);
            assert_eq!(
                advertise(peer(), width, &AtomicBool::new(true), None),
                Err(Error::Cancelled)
            );
            assert_eq!(
                advertise(client.git(), width, &cancelled, None),
                Err(Error::Failed)
            );
            let record = format!("{id}\trefs/heads/main\n");
            assert!(parse(record.repeat(2).as_bytes(), width, None).is_err());
            assert!(parse(record.trim_end().as_bytes(), width, None).is_err());
        }
    }
}
