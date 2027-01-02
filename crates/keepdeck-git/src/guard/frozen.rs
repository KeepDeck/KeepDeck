//! Expand includes in the real checkout. Subsequent processes see an
//! isolated common configuration, but the original HEAD, refs and index.
use super::{command, run};
use crate::{layout::Layout, GitError};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::{
    ffi::OsStrExt,
    fs::{symlink, MetadataExt, PermissionsExt},
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

mod includes;

const CONFIG_BYTES: usize = 1024 * 1024;

fn invalid() -> GitError {
    GitError::InvalidInput("Git configuration".into())
}

#[derive(Eq, PartialEq)]
struct Stamp {
    dev: u64,
    ino: u64,
    changed: (i64, i64),
}

fn stamp(path: &Path) -> Result<Option<Stamp>, GitError> {
    match path.metadata() {
        Ok(meta) => Ok(Some(Stamp {
            dev: meta.dev(),
            ino: meta.ino(),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(invalid()),
    }
}

#[derive(Default)]
struct Sources(BTreeMap<PathBuf, Option<Stamp>>);

impl Sources {
    fn watch(&mut self, path: PathBuf) -> Result<(), GitError> {
        if !self.0.contains_key(&path) {
            if self.0.len() >= 512 {
                return Err(invalid());
            }
            self.0.insert(path.clone(), stamp(&path)?);
        }
        Ok(())
    }

    fn include(&mut self, origin: &Path, value: &[u8]) -> Result<(), GitError> {
        let path = Path::new(OsStr::from_bytes(value));
        let path = if let Ok(rest) = path.strip_prefix("~") {
            PathBuf::from(std::env::var_os("HOME").ok_or_else(invalid)?).join(rest)
        } else if value.starts_with(b"~") || value.starts_with(b"%(prefix)") {
            return Err(invalid());
        } else {
            origin.parent().ok_or_else(invalid)?.join(path)
        };
        self.watch(path)
    }

    fn verify(&self) -> Result<(), GitError> {
        for (path, seen) in &self.0 {
            if stamp(path)? != *seen {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

pub(crate) struct Frozen {
    common: tempfile::TempDir,
    sources: Sources,
    pub fingerprint: [u8; 32],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Status,
    Index,
    UpdateRef,
}

impl Frozen {
    pub fn capture(dir: &Path, layout: &Layout) -> Result<Self, GitError> {
        Self::read(dir, layout, Use::Status)
    }

    pub fn for_index(layout: &Layout) -> Result<Self, GitError> {
        Self::read(&layout.root, layout, Use::Index)
    }

    pub fn for_update(layout: &Layout) -> Result<Self, GitError> {
        Self::read(&layout.root, layout, Use::UpdateRef)
    }

    fn read(dir: &Path, layout: &Layout, usage: Use) -> Result<Self, GitError> {
        let mut sources = Sources::default();
        for path in [
            layout.common.join("config"),
            layout.private.join("config.worktree"),
            layout.private.join("HEAD"),
            layout.common.join("info/attributes"),
            layout.common.join("info/exclude"),
        ] {
            sources.watch(path)?;
        }
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid())?;
        let (probe, _) = command(
            dir,
            &[
                "config",
                "--includes",
                "-z",
                "--show-scope",
                "--show-origin",
                "--list",
            ],
        );
        let dump = run(probe, Vec::new(), CONFIG_BYTES).map_err(|_| invalid())?;
        if dump.truncated {
            return Err(invalid());
        }
        let common = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|_| invalid())?;
        if common
            .path()
            .canonicalize()
            .map_err(|_| invalid())?
            .starts_with(&layout.root)
        {
            return Err(invalid());
        }
        let (config, conditions) = project(&layout.root, &dump.bytes, &mut sources, usage)?;
        conditions.watch(dir, common.path(), &mut sources)?;
        // An include may have changed before its origin became known.
        if sources
            .0
            .values()
            .flatten()
            .any(|s| s.changed > (started.as_secs() as i64, started.subsec_nanos() as i64))
        {
            return Err(invalid());
        }
        // Never mirror a config, commondir or an entire repository. Loose
        // refs stay live and packed refs can be replaced atomically by Git.
        for name in ["refs", "objects", "packed-refs", "shallow", "info"] {
            symlink(layout.common.join(name), common.path().join(name)).map_err(|_| invalid())?;
        }
        if usage == Use::UpdateRef {
            // HEAD's log lives in private, the branch log in common. A
            // collision must fail before preparing a ref transaction.
            for dir in [&layout.private, &layout.common] {
                match dir.join("logs").symlink_metadata() {
                    Ok(meta) if meta.is_dir() => {}
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    _ => return Err(invalid()),
                }
            }
            symlink(layout.common.join("logs"), common.path().join("logs"))
                .map_err(|_| invalid())?;
        }
        fs::write(common.path().join("config"), &config).map_err(|_| invalid())?;
        sources.verify()?;
        Ok(Self {
            common,
            sources,
            fingerprint: Sha256::digest(config).into(),
        })
    }

    pub fn configure(&self, git: &mut Command, layout: &Layout) {
        git.env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_DIR", &layout.private)
            .env("GIT_COMMON_DIR", self.common.path())
            .env("GIT_OBJECT_DIRECTORY", layout.common.join("objects"))
            .env("GIT_WORK_TREE", &layout.root);
    }

    // Worktree remove spawns status with the target's GIT_DIR and
    // GIT_WORK_TREE. Both processes inherit the projected common config,
    // but Git must validate and delete the real registration.
    pub fn configure_removal(&self, git: &mut Command, layout: &Layout) -> Result<(), GitError> {
        symlink(
            layout.common.join("worktrees"),
            self.common.path().join("worktrees"),
        )
        .map_err(|_| invalid())?;
        self.configure(git, layout);
        Ok(())
    }

    // A configured filter alone doesn't mean Git had to hash a file. After a
    // fatal status, vary only the required flags in the command-free projection.
    // Discard the raw result and confirm the failure wasn't transient.
    pub fn needs_clean(
        &self,
        dir: &Path,
        layout: &Layout,
        status: impl Fn() -> (Command, Vec<String>),
        cap: usize,
    ) -> bool {
        let (mut probe, args) = command(
            dir,
            &[
                "config",
                "-z",
                "--name-only",
                "--get-regexp",
                r"^filter\..*\.required$",
            ],
        );
        self.configure(&mut probe, layout);
        let Ok(keys) = run(probe, args, 16 * 1024) else {
            return false;
        };
        let Some(keys) = keys.bytes.strip_suffix(&[0]).filter(|_| !keys.truncated) else {
            return false;
        };
        // The projection can repeat an explicit required key when forcing
        // a driver. Keep the same driver limit and preserve arbitrary names.
        let keys: BTreeSet<_> = keys.split(|b| *b == 0).collect();
        if keys.len() > 128 {
            return false;
        }
        let (mut git, args) = status();
        git.env("GIT_CONFIG_COUNT", keys.len().to_string());
        for (i, key) in keys.into_iter().enumerate() {
            if !key.starts_with(b"filter.") || !key.ends_with(b".required") {
                return false;
            }
            git.env(format!("GIT_CONFIG_KEY_{i}"), OsStr::from_bytes(key))
                .env(format!("GIT_CONFIG_VALUE_{i}"), "false");
        }
        if !run(git, args, cap).is_ok_and(|out| !out.truncated) {
            return false;
        }
        let (git, args) = status();
        matches!(
            run(git, args, cap),
            Err(GitError::Command { status: Some(128), .. })
        )
    }

    pub fn verify(&self) -> Result<(), GitError> {
        self.sources.verify()
    }
}

// Git's -z listing separates scope, origin and record with NUL. Only
// the first LF of a record separates the key from a possibly empty value.
fn project<'a>(
    root: &Path,
    bytes: &'a [u8],
    sources: &mut Sources,
    usage: Use,
) -> Result<(Vec<u8>, includes::Conditions<'a>), GitError> {
    let mut conditions = includes::Conditions::default();
    let mut fields = bytes
        .strip_suffix(&[0])
        .ok_or_else(invalid)?
        .split(|b| *b == 0);
    let mut out = Vec::new();
    let mut drivers = BTreeSet::new();
    let mut hooks = BTreeSet::new();
    let mut key_bytes = 0;
    while let Some(scope) = fields.next() {
        let origin = fields.next().ok_or_else(invalid)?;
        let record = fields.next().ok_or_else(invalid)?;
        if scope == b"command" {
            // Only command()'s fixed overrides, applied again on execution.
            continue;
        }
        if !matches!(
            scope,
            b"local" | b"worktree" | b"system" | b"global" | b"unknown"
        ) {
            return Err(invalid());
        }
        let origin = Path::new(OsStr::from_bytes(
            origin.strip_prefix(b"file:").ok_or_else(invalid)?,
        ));
        let file = root.join(origin);
        sources.watch(file.clone())?;
        let mut pair = record.splitn(2, |b| *b == b'\n');
        let key = pair.next().ok_or_else(invalid)?;
        let value = pair.next();
        // Apple Git reads a file of its own and gives it no scope, even with
        // GIT_CONFIG_SYSTEM=/dev/null. Without a scope only a setting the
        // frozen commands never read is accepted, from a file that is there
        // to watch, and none of it is projected.
        if scope == b"unknown" {
            if !origin.is_absolute()
                || !file.metadata().is_ok_and(|meta| meta.is_file())
                || !matches!(key, b"credential.helper" | b"init.defaultbranch")
            {
                return Err(invalid());
            }
            continue;
        }
        let first = key.iter().position(|b| *b == b'.').ok_or_else(invalid)?;
        let last = key.iter().rposition(|b| *b == b'.').ok_or_else(invalid)?;
        let section = &key[..first];
        let var = &key[last + 1..];
        let sub = (last > first).then(|| &key[first + 1..last]);
        // Retain the existing index admission limits even though the
        // private config will never contain any executable commands.
        if usage != Use::Status && matches!(section, b"hook" | b"filter") {
            key_bytes += key.len() + scope.len() + 2;
            if key_bytes > 16 * 1024 {
                return Err(invalid());
            }
            if section == b"hook" && var == b"command" {
                hooks.insert(key);
            }
        }
        match (section, sub, var) {
            (b"includeif", Some(condition), b"path") => {
                conditions.push(file, condition, value)?;
                continue;
            }
            (b"include", None, b"path") => {
                sources.include(&file, value.ok_or_else(invalid)?)?;
                continue;
            }
            (b"extensions", None, b"worktreeconfig" | b"partialclone") => continue,
            (b"extensions", None, b"objectformat" | b"relativeworktrees")
            | (b"core", None, b"repositoryformatversion")
                if scope == b"local" => {}
            (b"extensions", None, b"refstorage") if value == Some(b"files") => continue,
            (b"extensions", _, _) => return Err(invalid()),
            (b"filter", Some(driver), b"clean" | b"process") => {
                drivers.insert(driver);
                if drivers.len() > 128 {
                    return Err(invalid());
                }
                continue;
            }
            (b"filter", Some(_), b"required") => {}
            (b"user" | b"committer", None, b"name" | b"email")
            | (b"user", None, b"useconfigonly")
            | (b"core", None, b"logallrefupdates")
                if usage == Use::UpdateRef => {}
            // Keep the original order of repeated fsync components. Git
            // applies its own durability, shared mode and umask rules.
            (b"core", None, b"sharedrepository" | b"fsync" | b"fsyncmethod" | b"fsyncobjectfiles")
                if usage != Use::Status => {}
            (
                b"core",
                None,
                b"filemode"
                | b"ignorecase"
                | b"precomposeunicode"
                | b"trustctime"
                | b"checkstat"
                | b"symlinks"
                | b"autocrlf"
                | b"safecrlf"
                | b"eol"
                | b"checkroundtripencoding"
                | b"attributesfile"
                | b"excludesfile"
                | b"bigfilethreshold"
                | b"protecthfs"
                | b"protectntfs"
                | b"sparsecheckout"
                | b"sparsecheckoutcone"
                | b"untrackedcache"
                | b"quotepath",
            ) => {}
            (b"branch", Some(_), b"remote" | b"merge") | (b"remote", Some(_), b"fetch") => {}
            (b"diff", None, b"renames" | b"renamelimit")
            | (b"status", None, b"renames" | b"renamelimit")
            | (b"index", None, b"version" | b"sparse") => {}
            _ => continue,
        }
        write_entry(&mut out, section, sub, var, value)?;
    }
    if hooks.len() + drivers.len() > 128 {
        return Err(invalid());
    }
    // Dropping an optional filter alone would silently stage raw bytes.
    // A required driver with no command fails on conversion, even if the
    // real configuration supplied a working clean or process command.
    for driver in drivers {
        write_entry(
            &mut out,
            b"filter",
            Some(driver),
            b"required",
            Some(b"true"),
        )?;
    }
    Ok((out, conditions))
}

fn write_entry(
    out: &mut Vec<u8>,
    section: &[u8],
    sub: Option<&[u8]>,
    var: &[u8],
    value: Option<&[u8]>,
) -> Result<(), GitError> {
    fn quote(out: &mut Vec<u8>, raw: &[u8]) {
        out.push(b'"');
        for byte in raw {
            match byte {
                b'\\' | b'"' => out.extend_from_slice(&[b'\\', *byte]),
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\t' => out.extend_from_slice(b"\\t"),
                _ => out.push(*byte),
            }
        }
        out.push(b'"');
    }
    out.push(b'[');
    out.extend_from_slice(section);
    if let Some(name) = sub {
        if name.iter().any(u8::is_ascii_control) {
            return Err(invalid());
        }
        out.push(b' ');
        quote(out, name);
    }
    out.extend_from_slice(b"]\n");
    out.extend_from_slice(var);
    if let Some(value) = value {
        out.push(b'=');
        quote(out, value);
    }
    out.push(b'\n');
    Ok(())
}

#[test]
fn settings_without_a_scope_are_accepted_only_when_inert_and_from_a_file() {
    fn read(root: &Path, origin: &Path, record: &str) -> Result<(Vec<u8>, Sources), GitError> {
        let dump = format!("unknown\0file:{}\0{record}\0", origin.display());
        let mut sources = Sources::default();
        let (config, _) = project(root, dump.as_bytes(), &mut sources, Use::UpdateRef)?;
        Ok((config, sources))
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let file = root.join("gitconfig");
    fs::write(&file, "").unwrap();
    let refused = |origin: &Path, record: &str| {
        matches!(read(root, origin, record), Err(GitError::InvalidInput(_)))
    };
    let inert = "credential.helper\nosxkeychain";
    let (config, sources) = read(root, &file, inert).unwrap();
    assert!(config.is_empty());
    assert!(read(root, &file, "init.defaultbranch\nmain").is_ok());

    assert!(refused(Path::new("gitconfig"), inert));
    assert!(refused(&root.join("missing"), inert));
    assert!(refused(root, inert));
    assert!(refused(&file, "core.autocrlf\ninput"));
    assert!(refused(&file, "user.name\nSomeone"));
    assert!(refused(&file, "include.path\n/tmp/more"));

    // The accepted file is one of the watched sources.
    sources.verify().unwrap();
    fs::remove_file(&file).unwrap();
    assert!(sources.verify().is_err());
}
