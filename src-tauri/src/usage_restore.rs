//! `keepdeck --restore-usage <backup>`: the usage history put back from a
//! backup, with the app closed. A thin door: it takes the settings folder as
//! the app does, hands the work to `keepdeck-usage` and says what came of it.
//! Whatever is asked of it, it never goes on to start the app.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use keepdeck_lifecycle::domain::single::{patience, Holder};
use keepdeck_sqlite::Error;
use keepdeck_usage::infrastructure::ledger::restore::{restore, Answer, Ended, NotRestored, Restored};

use crate::fs_claim::{claim_within, holder, Refusal};
use crate::single::JOURNAL_FOLDER;

const FLAG: &str = "--restore-usage";

/// What macOS itself starts an app with.
const SYSTEMS_OWN: [&str; 3] = ["-psn_", "-NS", "-Apple"];

#[derive(Debug, PartialEq)]
enum Asked {
    /// The app, as with no argument at all.
    App,
    Restore(PathBuf),
    NoBackup,
    TooMany,
    Unknown(OsString),
}

/// What the arguments behind the program's name ask for. Only what the
/// system adds starts the app: a misspelt option must not.
fn asked(args: &[OsString]) -> Asked {
    let starts_with = |arg: &OsStr, prefix: &str| arg.as_encoded_bytes().starts_with(prefix.as_bytes());
    match args {
        [] => Asked::App,
        [flag] if flag == FLAG => Asked::NoBackup,
        [flag, backup] if flag == FLAG && backup.is_empty() => Asked::NoBackup,
        [flag, backup] if flag == FLAG => Asked::Restore(backup.into()),
        [flag, ..] if flag == FLAG => Asked::TooMany,
        [first, rest @ ..] if SYSTEMS_OWN.iter().any(|own| starts_with(first, own)) => {
            rest.iter().find(|arg| starts_with(arg, "--")).map_or(Asked::App, |arg| Asked::Unknown(arg.clone()))
        }
        [first, ..] => Asked::Unknown(first.clone()),
    }
}

/// Carry the restore out if it is asked for, and end the process; also when
/// something is asked for that there is not. Returns to start the app.
pub fn run_usage_restore_if_requested() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let usage = format!("Usage: keepdeck {FLAG} <backup>");
    let wrong = match asked(&args) {
        Asked::App => return,
        Asked::Restore(backup) => std::process::exit(carry_out(&backup)),
        Asked::NoBackup => "name the backup to go back to".to_owned(),
        Asked::TooMany => "name one backup, in quotes if there are spaces in its name".to_owned(),
        Asked::Unknown(arg) => format!("there is no option {}", arg.display()),
    };
    eprintln!("KeepDeck: {wrong}. {usage}");
    std::process::exit(2);
}

fn carry_out(backup: &Path) -> i32 {
    let Some(home) = crate::paths::keepdeck_home() else {
        eprintln!("KeepDeck: there is no home folder to look for the usage history in.");
        return 1;
    };
    let root = home.join(JOURNAL_FOLDER);
    let _claim = match claim_within(&root, patience(holder(&root)).duration()) {
        Ok(claim) => claim,
        Err(refusal) => {
            eprintln!("KeepDeck: {}", not_claimed(&home, &refusal));
            return 1;
        }
    };
    eprintln!("KeepDeck: restoring the usage history in {}. If this is interrupted, run it again, or open this version of KeepDeck once.", home.display());
    let Answer { ended, outcome } = restore(&home, backup);
    if let Some(ended) = &ended {
        println!("{}", earlier(ended));
    }
    match outcome {
        Ok(restored) => {
            println!("{}", done(&restored));
            0
        }
        Err(why) => {
            eprintln!("KeepDeck: {}", not_done(&why, ended.is_some()));
            1
        }
    }
}

fn not_claimed(home: &Path, refusal: &Refusal) -> String {
    match refusal {
        Refusal::Held { holder: Some(Holder { pid, .. }) } => format!("KeepDeck is running (process {pid}). Quit it and run this again."),
        Refusal::Held { holder: None } => "KeepDeck is running. Quit it and run this again.".to_owned(),
        Refusal::Fault { error, .. } => format!("the folder {} cannot be used: {error}.", home.display()),
    }
}

fn earlier(ended: &Ended) -> String {
    let first = "An earlier restore had been interrupted and was finished first.";
    match &ended.aside {
        Some(aside) => format!("{first} The usage history from before it is kept in {}.", aside.display()),
        None => first.to_owned(),
    }
}

fn done(restored: &Restored) -> String {
    let Some(aside) = &restored.aside else { return "The usage history is restored. There was none in its place.".to_owned() };
    let since = match restored.since {
        Some(0) => "Nothing was recorded since the backup.".to_owned(),
        Some(1) => "1 entry was recorded since the backup and is only in the history kept aside.".to_owned(),
        Some(entries) => format!("{entries} entries were recorded since the backup and are only in the history kept aside."),
        None => "How much was recorded since the backup cannot be told.".to_owned(),
    };
    format!("The usage history is restored. The one before is kept in {}. {since}", aside.display())
}

/// `ended`: an earlier restore was ended, so something did change.
fn not_done(why: &NotRestored, ended: bool) -> String {
    let unchanged = if ended { "Nothing else was changed." } else { "Nothing was changed." };
    match why {
        NotRestored::TheStore => format!("that is the usage history itself, not a backup of it. {unchanged}"),
        NotRestored::Backup(error) => format!("the backup cannot be read: {}. {unchanged}", words(error)),
        NotRestored::NotSound => format!("the backup is damaged, or is no usage history this version can use. {unchanged}"),
        NotRestored::InUse => "another program has the usage history open, perhaps an older KeepDeck. Quit it and run this again.".to_owned(),
        NotRestored::Disk(error) => format!("the usage history could not be restored: {}. Run this again, or open this version of KeepDeck once: either ends what was begun.", words(error)),
    }
}

fn words(error: &Error) -> String {
    match error {
        Error::Busy => "another program has it open".to_owned(),
        Error::DiskFull => "the disk is full".to_owned(),
        Error::Refused { path, detail, .. } => format!("{}: {detail}", path.display()),
        Error::Damaged { detail } | Error::NotADatabase { detail } | Error::Io { detail } | Error::Other { detail } => detail.clone(),
    }
}

/// The command that restores `backup` in `home`, word by word. It names the
/// folder, for a terminal can have another one set than the app had.
pub(crate) fn command(home: &Path, program: &Path, backup: &str) -> Vec<String> {
    vec!["/usr/bin/env".into(), format!("KEEPDECK_HOME={}", home.display()), program.display().to_string(), FLAG.into(), backup.into()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked_with(args: &[&str]) -> Asked {
        asked(&args.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn only_no_argument_or_the_systems_own_starts_the_app() {
        assert_eq!(asked_with(&[]), Asked::App);
        for own in [&["-psn_0_1234"][..], &["-NSDocumentRevisionsDebugMode", "YES"], &["-ApplePersistenceIgnoreState", "YES"]] {
            assert_eq!(asked_with(own), Asked::App, "{own:?}");
        }
        for (args, unknown) in [
            (&["--restore-usge", "a.bak"][..], "--restore-usge"),
            (&["-restore-usage", "a.bak"], "-restore-usage"),
            (&["--restore-usage=a.bak"], "--restore-usage=a.bak"),
            (&["restore-usage", "a.bak"], "restore-usage"),
            (&["a.bak", "--restore-usage"], "a.bak"),
            (&["-NSQuitAlwaysKeepsWindows", "NO", "--restore-usage"], "--restore-usage"),
            (&["--help"], "--help"),
            (&[""], ""),
        ] {
            assert_eq!(asked_with(args), Asked::Unknown(unknown.into()), "{args:?}");
        }
    }

    #[test]
    fn a_restore_names_exactly_one_backup() {
        assert_eq!(asked_with(&["--restore-usage", "usage.sqlite.v4.bak"]), Asked::Restore("usage.sqlite.v4.bak".into()));
        assert_eq!(asked_with(&["--restore-usage"]), Asked::NoBackup);
        assert_eq!(asked_with(&["--restore-usage", ""]), Asked::NoBackup);
        assert_eq!(asked_with(&["--restore-usage", "my", "copy.bak"]), Asked::TooMany);
    }

    #[test]
    fn the_command_shown_is_one_the_door_takes() {
        let words = command(Path::new("/a home"), Path::new("/KeepDeck"), "usage.sqlite.v4.bak");
        assert_eq!(words[..3], ["/usr/bin/env", "KEEPDECK_HOME=/a home", "/KeepDeck"]);
        let args: Vec<&str> = words[3..].iter().map(String::as_str).collect();
        assert_eq!(asked_with(&args), Asked::Restore("usage.sqlite.v4.bak".into()));
    }

    #[test]
    fn how_much_is_only_in_the_history_kept_aside_is_said() {
        let said = |since| done(&Restored { aside: Some("/h/usage.sqlite.aside.1.bak".into()), since });
        assert!(said(Some(30)).ends_with("kept in /h/usage.sqlite.aside.1.bak. 30 entries were recorded since the backup and are only in the history kept aside."));
        assert!(said(None).ends_with("How much was recorded since the backup cannot be told."));
    }

    #[test]
    fn nothing_is_said_to_be_unchanged_when_an_earlier_restore_was_finished() {
        assert!(not_done(&NotRestored::NotSound, false).ends_with("Nothing was changed."));
        assert!(not_done(&NotRestored::NotSound, true).ends_with("Nothing else was changed."));
        let ended = Ended { aside: Some("/h/usage.sqlite.aside.1.bak".into()) };
        assert!(earlier(&ended).ends_with("kept in /h/usage.sqlite.aside.1.bak."));
    }
}
