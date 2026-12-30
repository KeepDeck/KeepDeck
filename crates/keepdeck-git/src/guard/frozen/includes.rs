//! Git lists inactive includeIf keys too. Evaluate their *conditions*
//! together in the original checkout, using a private marker instead of
//! any user-supplied path. Even an active missing file must stay watched.
use super::{command, invalid, run, write_entry, GitError, Sources, CONFIG_BYTES};
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Conditions<'a> {
    probe: Vec<u8>,
    paths: Vec<(PathBuf, Option<&'a [u8]>)>,
}

impl<'a> Conditions<'a> {
    pub(super) fn push(
        &mut self,
        origin: PathBuf,
        condition: &[u8],
        value: Option<&'a [u8]>,
    ) -> Result<(), GitError> {
        if self.paths.len() >= 512 {
            return Err(invalid());
        }
        // A ./ gitdir pattern is relative to the original config file,
        // not to our probe. Keep its directory literal in Git's wildmatch.
        let mut absolute = Vec::new();
        let mut pattern = condition;
        for prefix in [b"gitdir:".as_slice(), b"gitdir/i:"] {
            if condition.len() >= prefix.len() && condition[..prefix.len()].eq_ignore_ascii_case(prefix) {
                if let Some(tail) = condition[prefix.len()..].strip_prefix(b"./") {
                    let source = origin.canonicalize().map_err(|_| invalid())?;
                    // Let Git decide whether the condition name is recognized.
                    absolute.extend_from_slice(&condition[..prefix.len()]);
                    for &byte in source.parent().ok_or_else(invalid)?.as_os_str().as_bytes() {
                        if matches!(byte, b'*' | b'?' | b'[' | b'\\') {
                            absolute.push(b'\\');
                        }
                        absolute.push(byte);
                    }
                    if !absolute.ends_with(b"/") {
                        absolute.push(b'/');
                    }
                    absolute.extend_from_slice(tail);
                    pattern = &absolute;
                }
                break;
            }
        }
        writeln!(self.probe, "[keepdeck]\nincludeProbe={}", self.paths.len()).map_err(|_| invalid())?;
        write_entry(&mut self.probe, b"includeIf", Some(pattern), b"path", Some(b"hit"))?;
        if self.probe.len() > CONFIG_BYTES {
            return Err(invalid());
        }
        self.paths.push((origin, value));
        Ok(())
    }

    pub(super) fn watch(self, dir: &Path, scratch: &Path, sources: &mut Sources) -> Result<(), GitError> {
        if self.paths.is_empty() {
            return Ok(());
        }
        let path = scratch.join("conditions");
        fs::write(&path, self.probe).map_err(|_| invalid())?;
        fs::write(scratch.join("hit"), b"[keepdeck]\nincludeProbe=hit\n").map_err(|_| invalid())?;
        let (mut git, _) = command(dir, &["config", "--includes", "-z", "--get-all", "keepdeck.includeProbe"]);
        git.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "include.path")
            .env("GIT_CONFIG_VALUE_0", path);
        let output = run(git, Vec::new(), CONFIG_BYTES).map_err(|_| invalid())?;
        if output.truncated {
            return Err(invalid());
        }
        let mut rows = output.bytes.split(|&b| b == 0).peekable();
        for (index, (file, value)) in self.paths.into_iter().enumerate() {
            if rows.next() != Some(index.to_string().as_bytes()) {
                return Err(invalid());
            }
            if rows.next_if(|row| *row == b"hit").is_some() {
                sources.include(&file, value.ok_or_else(invalid)?)?;
            }
        }
        if rows.next() != Some(b"".as_slice()) || rows.next().is_some() {
            return Err(invalid());
        }
        Ok(())
    }
}

#[test]
fn relative_gitdir_conditions_preserve_case_and_watch_only_active_paths() {
    use crate::checkout::Checkout;
    use std::{env, process::Command};

    const CHILD: &str = "KEEPDECK_TEST_RELATIVE_GITDIR";
    if let Some(home) = env::var_os(CHILD) {
        let home = PathBuf::from(home);
        let repo = home.join("repo");
        let checkout = Checkout::open(&repo).unwrap();
        let frozen = super::Frozen::capture(&repo, checkout.layout()).unwrap();
        fs::write(home.join("inactive"), "[core]\nfilemode = false\n").unwrap();
        frozen.verify().unwrap();
        fs::write(home.join("active"), "[core]\nfilemode = false\n").unwrap();
        assert!(frozen.verify().is_err());
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let repo = home.join("repo");
    fs::create_dir(&repo).unwrap();
    crate::support::git(&repo, &["init", "-qb", "main"], b"");
    fs::write(
        home.join(".gitconfig"),
        "[includeIf \"GitDir:./repo/.git\"]\n path = %(prefix)/share/gitconfig\n path = inactive\n\
         [includeIf \"gitdir/i:./REPO/.GIT\"]\n path = active\n",
    )
    .unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "guard::frozen::includes::relative_gitdir_conditions_preserve_case_and_watch_only_active_paths",
        ])
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap())
        .env("HOME", &home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(CHILD, &home)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(home.join("active").is_file());
}
