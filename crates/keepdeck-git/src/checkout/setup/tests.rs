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
fn setup_on_another_device_uses_a_private_sibling_and_keeps_a_replacement() {
    let volume = tempdir().unwrap();
    let path = volume.path().join("chosen");
    fs::create_dir(&path).unwrap();
    let at = Destination::inspect(&path).unwrap();
    let stop = AtomicBool::new(false);
    let device = path.metadata().unwrap().dev();
    let prepare = || {
        let scratch = at.scratch(Some(device.wrapping_add(1))).unwrap();
        assert_eq!(scratch.root().parent(), at.path().parent());
        assert_eq!(scratch.root().metadata().unwrap().mode() & 0o077, 0);
        let command = scratch.git();
        stage(scratch, command, None, &stop).unwrap()
    };
    let first = prepare();
    assert!(path.read_dir().unwrap().next().is_none());
    let sibling = first.scratch.root().to_owned();
    fs::rename(&sibling, volume.path().join("moved")).unwrap();
    fs::create_dir(&sibling).unwrap();
    fs::write(sibling.join("note"), b"mine").unwrap();
    assert_eq!(at.publish(first, &stop), Err(Error::Changed));
    assert_eq!(fs::read(sibling.join("note")).unwrap(), b"mine");
    let second = prepare();
    let temporary = second.scratch.root().to_owned();
    at.publish(second, &stop).unwrap();
    assert!(!temporary.exists());
    assert!(Checkout::open(&path).is_ok());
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
fn clone_reports_a_late_unrelated_file_without_removing_it_or_rolling_back() {
    let server = tempdir().unwrap();
    git(server.path(), &["init", "-q"], b"");
    fs::create_dir(server.path().join("src")).unwrap();
    fs::write(server.path().join("src/main"), b"mine").unwrap();
    git(server.path(), &["add", "src"], b"");
    git(server.path(), &["commit", "-qm", "first"], b"");
    let stop = AtomicBool::new(false);
    for late in ["note", "src/note"] {
        let home = tempdir().unwrap();
        let at = Destination::inspect(home.path()).unwrap();
        let scratch = Scratch::empty().unwrap();
        let mut cmd = scratch.git();
        cmd.env("GIT_ALLOW_PROTOCOL", "file");
        let pending = stage(scratch, cmd, server.path().to_str(), &stop).unwrap();
        let note = home.path().join(late);
        let result = at.install(pending, &stop, || {
            if !home.path().join(".git").exists() {
                fs::write(&note, b"outside").unwrap();
            }
        });
        assert_eq!(result, Err(Error::Partial));
        assert_eq!(fs::read(note).unwrap(), b"outside");
        assert_eq!(fs::read(home.path().join("src/main")).unwrap(), b"mine");
        assert!(home.path().join(".git").is_dir());
    }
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
