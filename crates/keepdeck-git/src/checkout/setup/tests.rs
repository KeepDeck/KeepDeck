use super::*;
use crate::{checkout::Checkout, support::git};
use tempfile::tempdir;

#[test]
fn init_keeps_files_and_rejects_replaced_roots_and_markers() {
    let home = tempdir().unwrap();
    let path = home.path().join("chosen");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("note"), b"mine").unwrap();
    let stop = AtomicBool::new(false);
    let at = Destination::inspect(&path).unwrap();
    let pending = at.prepare(None, &stop).unwrap();
    fs::rename(&path, home.path().join("old")).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(at.publish(pending, &stop), Err(Error::Changed));
    assert!(!path.join(".git").exists());
    let path = home.path().join("old");
    let at = Destination::inspect(&path).unwrap();
    let pending = at.prepare(None, &stop).unwrap();
    fs::write(path.join(".git"), b"broken").unwrap();
    assert!(Destination::inspect(&path).is_none());
    assert_eq!(at.publish(pending, &stop), Err(Error::Changed));
    assert_eq!(fs::read(path.join(".git")).unwrap(), b"broken");
    fs::remove_file(path.join(".git")).unwrap();
    at.publish(at.prepare(None, &stop).unwrap(), &stop).unwrap();
    assert_eq!(fs::read(path.join("note")).unwrap(), b"mine");
    assert!(Checkout::open(&path).is_ok());
    fs::create_dir(path.join("sub")).unwrap();
    assert!(Destination::inspect(&path.join("sub")).is_none());
}

#[test]
fn clone_rejects_untrusted_addresses_before_running_git() {
    let home = tempdir().unwrap();
    let at = Destination::inspect(home.path()).unwrap();
    let stop = AtomicBool::new(false);
    for url in [
        "file:///tmp/x",
        "https://u:pass@example.com/project",
        "ext::cmd",
        "-h",
    ] {
        assert!(matches!(
            at.prepare(Some(url), &stop),
            Err(Error::InvalidUrl)
        ));
    }
    stop.store(true, Ordering::Release);
    assert!(matches!(
        at.prepare(Some("https://example.invalid/team/project"), &stop),
        Err(Error::Cancelled)
    ));
}

#[test]
fn clone_cancellation_and_a_late_occupant_leave_the_destination_intact() {
    let server = tempdir().unwrap();
    git(server.path(), &["init", "-q"], b"");
    fs::write(server.path().join("note"), b"source").unwrap();
    git(server.path(), &["add", "note"], b"");
    git(server.path(), &["commit", "-qm", "first"], b"");
    let stop = AtomicBool::new(false);
    let prepare = || {
        let scratch = Scratch::empty().unwrap();
        let mut cmd = scratch.git();
        cmd.env("GIT_ALLOW_PROTOCOL", "file");
        stage(scratch, cmd, server.path().to_str(), &stop).unwrap()
    };
    let home = tempdir().unwrap();
    let at = Destination::inspect(home.path()).unwrap();
    let pending = prepare();
    stop.store(true, Ordering::Release);
    assert_eq!(at.publish(pending, &stop), Err(Error::Cancelled));
    assert!(home.path().read_dir().unwrap().next().is_none());
    stop.store(false, Ordering::Release);
    let pending = prepare();
    let note = home.path().join("note");
    fs::write(&note, b"local").unwrap();
    assert_eq!(at.publish(pending, &stop), Err(Error::Occupied));
    assert!(matches!(
        at.prepare(Some("https://example.invalid/repo"), &stop),
        Err(Error::Occupied)
    ));
    assert_eq!(fs::read(&note).unwrap(), b"local");
    assert!(!home.path().join(".git").exists());
    fs::remove_file(&note).unwrap();
    at.publish(prepare(), &stop).unwrap();
    assert_eq!(fs::read(&note).unwrap(), b"source");
    assert_eq!(
        git(home.path(), &["rev-parse", "HEAD"], b""),
        git(server.path(), &["rev-parse", "HEAD"], b"")
    );
    assert_eq!(git(home.path(), &["status", "--porcelain"], b""), "");
}
