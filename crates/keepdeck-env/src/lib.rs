//! `keepdeck-env` — the environment for spawned children: PATH augmentation,
//! program resolution, and a UTF-8 locale.
//!
//! A GUI-launched macOS app inherits launchd's stripped `PATH`
//! (`/usr/bin:/bin:/usr/sbin:/sbin`), so user-installed CLIs (`claude`, `codex`,
//! `opencode`) and their toolchains aren't found. We rebuild a fuller `PATH` —
//! the login shell's `PATH` plus well-known install dirs, merged over the
//! inherited one — and resolve programs against it. Computed once per process;
//! the login-shell probe is the only cost and it's cached.
//!
//! This is the single source of "where to find a binary", shared by the PTY
//! layer (resolving the program to spawn) and the agent layer (detecting which
//! agent CLIs are installed) so the two never disagree.
//!
//! The same launchd environment also carries no `LANG`/`LC_*`, so [`utf8_lang`]
//! supplies the UTF-8 locale that terminal children need (see its docs for the
//! pbcopy/MacRoman failure this prevents).

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The augmented `PATH` for spawned children and agent detection, computed once.
pub fn augmented_path() -> &'static OsStr {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(build_path).as_os_str()
}

/// The locale handed to children that would otherwise have none. Only the
/// charmap matters (UTF-8); the language part is the conventional tool default.
pub const FALLBACK_UTF8_LANG: &str = "en_US.UTF-8";

/// A UTF-8 `LANG` for spawned children when the inherited environment selects
/// no UTF-8 locale, computed once; `None` when the environment already does.
///
/// A GUI-launched app gets launchd's environment, which has no `LANG`/`LC_*`,
/// so everything inside a pane runs in the C locale and locale-sensitive tools
/// treat text as MacRoman — `pbcopy` then garbles every non-ASCII copy (its
/// UTF-8 stdin is read as MacRoman and re-encoded onto the pasteboard).
/// Terminal emulators set `LANG` for their children for exactly this reason.
///
/// An inherited non-UTF-8 `LC_ALL` would still beat the `LANG` we add —
/// deliberately not overridden: whoever set it asked for that locale.
pub fn utf8_lang() -> Option<&'static str> {
    static NEEDED: OnceLock<bool> = OnceLock::new();
    NEEDED
        .get_or_init(|| needs_utf8_lang(std::env::vars()))
        .then_some(FALLBACK_UTF8_LANG)
}

/// True when none of `LC_ALL`/`LC_CTYPE`/`LANG` in `vars` selects a UTF-8
/// charmap (a value containing "UTF-8"/"utf8", any case).
fn needs_utf8_lang(vars: impl IntoIterator<Item = (String, String)>) -> bool {
    !vars.into_iter().any(|(key, value)| {
        matches!(key.as_str(), "LC_ALL" | "LC_CTYPE" | "LANG")
            && value.to_ascii_lowercase().replace('-', "").contains("utf8")
    })
}

/// Resolve a bare command name to an absolute path using `path`, for spawning.
/// Returns the command unchanged if it already contains a `/` or isn't found on
/// `path` (let the spawn surface the "not found" error as before).
pub fn resolve_program(command: &str, path: &OsStr) -> OsString {
    if command.is_empty() || command.contains('/') {
        return command.into();
    }
    find_program(command, path)
        .map(PathBuf::into_os_string)
        .unwrap_or_else(|| command.into())
}

/// Find `command` on `path`, returning the absolute path of the first executable
/// match, or `None` if it isn't installed. Unlike [`resolve_program`] this
/// reports absence (for detection): `None` means "not found", not "spawn it and
/// let it fail". A `command` that is itself a path is checked directly.
pub fn find_program(command: &str, path: &OsStr) -> Option<PathBuf> {
    if command.is_empty() {
        return None;
    }
    if command.contains('/') {
        let direct = Path::new(command);
        return is_executable(direct).then(|| direct.to_path_buf());
    }
    std::env::split_paths(path)
        .map(|dir| dir.join(command))
        .find(|candidate| is_executable(candidate))
}

fn build_path() -> OsString {
    let mut seen: HashSet<OsString> = HashSet::new();
    let mut dirs: Vec<PathBuf> = Vec::new();

    // Login shell first (the user's real PATH), then the inherited PATH, then
    // well-known install dirs — first occurrence wins.
    if let Some(login) = login_shell_path() {
        add_dirs(std::env::split_paths(&login), &mut dirs, &mut seen);
    }
    if let Some(current) = std::env::var_os("PATH") {
        add_dirs(std::env::split_paths(&current), &mut dirs, &mut seen);
    }
    add_dirs(well_known_dirs(), &mut dirs, &mut seen);

    std::env::join_paths(&dirs).unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
}

fn add_dirs<I: IntoIterator<Item = PathBuf>>(
    entries: I,
    dirs: &mut Vec<PathBuf>,
    seen: &mut HashSet<OsString>,
) {
    for dir in entries {
        let key = dir.as_os_str().to_os_string();
        if !key.is_empty() && seen.insert(key) {
            dirs.push(dir);
        }
    }
}

/// How long the login shell has to say its `PATH`.
const PROBE_WAIT: Duration = Duration::from_secs(3);

/// Capture `PATH` from the user's login shell (`$SHELL -ilc 'printf %s "$PATH"'`).
fn login_shell_path() -> Option<String> {
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty())?;
    let mut probe = Command::new(&shell);
    probe.arg("-ilc").arg(r#"printf %s "$PATH""#);
    said_path(probe, PROBE_WAIT)
}

/// What `probe` prints, as a `PATH`, if it says it and ends within `wait`.
///
/// Started as a helper, the leader of a group of its own: an rc file that
/// hangs can't leak. One deadline holds both the shell's stdout and its end
/// — an rc that sent the shell's output elsewhere and waits closes the one
/// and never reaches the other. At the deadline the group is killed — the
/// shell and whatever its rc started, which hold its stdout too — and the
/// shell reaped, which closes the stdout and so ends the reader thread (vs. a
/// bare `Command::output()`, whose worker would stay blocked reading a live
/// process). What the shell left in its group when it ended goes as the
/// helper is let go.
fn said_path(mut probe: Command, wait: Duration) -> Option<String> {
    probe
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let deadline = Instant::now() + wait;
    let mut child = keepdeck_proc::spawn(&mut probe).ok()?;

    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        let _ = tx.send(out);
    });

    let said = rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok();
    let ended = said.is_some() && child.wait_until(deadline).is_some();
    if !ended {
        // A hung rc file: agents may resolve against the bare PATH now.
        log::warn!("login shell PATH probe timed out after {wait:?}; using the inherited PATH");
        child.kill_tree();
        let _ = child.wait();
        return None;
    }
    let path = said.unwrap_or_default().trim().to_string();
    (!path.is_empty()).then_some(path)
}

/// Common install dirs that a stripped `PATH` misses (Homebrew, Cargo, npm/bun,
/// etc.). Harmless when absent — non-existent dirs just never resolve anything.
fn well_known_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/opt/homebrew/sbin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        for sub in [
            ".cargo/bin",
            ".local/bin",
            ".bun/bin",
            ".deno/bin",
            ".volta/bin",
            ".npm-global/bin",
        ] {
            dirs.push(home.join(sub));
        }
    }
    dirs
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn empty_environment_needs_a_utf8_lang() {
        assert!(needs_utf8_lang(vars(&[])));
    }

    #[test]
    fn any_utf8_locale_var_satisfies_it() {
        assert!(!needs_utf8_lang(vars(&[("LANG", "en_US.UTF-8")])));
        assert!(!needs_utf8_lang(vars(&[("LC_CTYPE", "UTF-8")])));
        assert!(!needs_utf8_lang(vars(&[("LC_ALL", "ru_RU.utf8")])));
    }

    #[test]
    fn non_utf8_locales_still_need_one() {
        assert!(needs_utf8_lang(vars(&[("LANG", "C"), ("LC_ALL", "POSIX")])));
    }

    #[test]
    fn utf8_in_unrelated_vars_does_not_count() {
        assert!(needs_utf8_lang(vars(&[("EDITOR", "vim-utf8"), ("LANG", "C")])));
    }

    #[test]
    fn keeps_a_command_with_a_slash() {
        assert_eq!(
            resolve_program("/bin/echo", OsStr::new("/nope")),
            OsString::from("/bin/echo"),
        );
    }

    #[test]
    fn finds_an_executable_on_the_path() {
        let resolved = resolve_program("sh", OsStr::new("/usr/bin:/bin"));
        assert!(
            resolved == OsStr::new("/bin/sh") || resolved == OsStr::new("/usr/bin/sh"),
            "expected an absolute /bin/sh-ish path, got {resolved:?}",
        );
    }

    #[test]
    fn returns_the_bare_name_when_not_found() {
        assert_eq!(
            resolve_program("keepdeck-no-such-binary-xyz", OsStr::new("/usr/bin:/bin")),
            OsString::from("keepdeck-no-such-binary-xyz"),
        );
    }

    #[test]
    fn find_program_reports_absence_as_none() {
        assert_eq!(
            find_program("keepdeck-no-such-binary-xyz", OsStr::new("/usr/bin:/bin")),
            None,
        );
    }

    #[test]
    fn find_program_returns_the_resolved_absolute_path() {
        let found = find_program("sh", OsStr::new("/usr/bin:/bin"))
            .expect("sh should resolve on a standard PATH");
        assert!(found.is_absolute());
        assert!(found.ends_with("sh"));
        assert!(is_executable(&found));
    }

    #[test]
    fn find_program_checks_a_slash_command_directly() {
        assert_eq!(
            find_program("/bin/sh", OsStr::new("/nope")),
            Some(PathBuf::from("/bin/sh")),
        );
        assert_eq!(find_program("/no/such/path", OsStr::new("/nope")), None);
    }

    #[test]
    fn find_program_treats_empty_as_absent() {
        assert_eq!(find_program("", OsStr::new("/usr/bin:/bin")), None);
    }

    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }

    /// Whether `pid` is gone, waiting up to a second for it to go: an orphan
    /// is reaped by init, not by us, and not at once.
    fn gone(pid: i32) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(1);
        loop {
            // SAFETY: signal 0 only asks whether the process exists.
            if unsafe { kill(pid, 0) } != 0 {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                // SAFETY: the test's own leftover, killed so it does not outlive it.
                unsafe { kill(pid, 9) };
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A shell whose rc hangs, having started a child of its own: the
    /// probe's deadline kills the child with the shell, at once. A child
    /// only asked to stop — as the helper, let go, asks what is left of its
    /// group — would say so before it went.
    #[test]
    fn a_probe_out_of_time_kills_what_the_shell_started_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let (pid, asked) = (dir.path().join("pid"), dir.path().join("asked"));
        // Ready once it says its pid: by then a TERM would be heard.
        let child = dir.path().join("child.sh");
        std::fs::write(
            &child,
            format!(
                "trap 'echo > \"{}\"; exit' TERM\necho $$ > \"{}\"\nwhile :; do sleep 1; done\n",
                asked.display(),
                pid.display(),
            ),
        )
        .unwrap();
        let mut probe = Command::new("/bin/sh");
        probe
            .arg("-c")
            .arg(format!("/bin/sh \"{}\" & wait", child.display()));
        assert_eq!(said_path(probe, Duration::from_secs(1)), None);
        let child: i32 = std::fs::read_to_string(&pid)
            .expect("the shell's child was ready before the deadline")
            .trim()
            .parse()
            .unwrap();
        assert!(gone(child), "the shell's child {child} outlived the probe");
        assert!(
            !asked.exists(),
            "the shell's child was asked to stop, not killed by the deadline"
        );
    }

    /// The deadline holds the shell's end too, not only its stdout: a shell
    /// whose rc sent its output elsewhere and hangs is killed at it, where
    /// the wait for its end had none.
    #[test]
    fn a_shell_hanging_after_its_stdout_closed_is_killed_at_the_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let pid = dir.path().join("pid");
        let mut probe = Command::new("/bin/sh");
        probe.arg("-c").arg(format!(
            "exec >/dev/null; echo $$ > \"{}\"; while :; do sleep 1; done",
            pid.display()
        ));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(said_path(probe, Duration::from_secs(1)));
        });
        let said = rx.recv_timeout(Duration::from_secs(10));
        let shell: i32 = std::fs::read_to_string(&pid)
            .expect("the shell was ready before the deadline")
            .trim()
            .parse()
            .unwrap();
        if said.is_err() {
            // SAFETY: the test's own hung shell, killed with its group so it
            // does not outlive the test.
            unsafe { kill(-shell, 9) };
            panic!("the probe waited for the hung shell past its deadline");
        }
        assert_eq!(said.unwrap(), None);
        assert!(gone(shell), "the hung shell {shell} outlived the probe");
    }

    #[test]
    fn add_dirs_dedupes_and_keeps_first_occurrence() {
        let mut dirs = Vec::new();
        let mut seen = HashSet::new();
        add_dirs(
            [
                PathBuf::from("/a"),
                PathBuf::from("/b"),
                PathBuf::from("/a"), // duplicate
                PathBuf::from(""),   // empty skipped
                PathBuf::from("/c"),
            ],
            &mut dirs,
            &mut seen,
        );
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/a"),
                PathBuf::from("/b"),
                PathBuf::from("/c"),
            ],
        );
    }
}
