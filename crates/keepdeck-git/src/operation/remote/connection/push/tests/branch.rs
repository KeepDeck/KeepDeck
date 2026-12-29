use super::*;

const REMOTE: &str = "team/fork";
const TOPIC: &str = "refs/heads/fix/ui";
const TRACKING: &str = "refs/remotes/team/fork/fix/ui";

fn clone_branch(dir: &Path, server: &Path, format: &str) -> (Checkout, String) {
    git(server, &["init", "--bare", "-qb", "main", format], b"");
    let tree = support::tree(server, &[]);
    let id = git(server, &["commit-tree", &tree, "-m", "shared"], b"");
    git(server, &["update-ref", "HEAD", &id], b"");
    git(server, &["update-ref", TOPIC, &id], b"");
    let url = format!("file://{}", server.display());
    git(
        dir,
        &["clone", "-q", "--no-local", "-o", REMOTE, &url, "."],
        b"",
    );
    git(dir, &["remote", "set-url", REMOTE, FETCH], b"");
    git(dir, &["remote", "set-url", "--push", REMOTE, PUSH], b"");
    git(dir, &["branch", "--track", "review", TRACKING], b"");
    (Checkout::open(dir).unwrap(), id)
}

fn plan(c: &Checkout, server: &Path, expected: &str) -> Result<Prepared, Error> {
    let v = snapshot::read_for_index(c).unwrap().version;
    Contact::plan(c, REMOTE, Direction::Push, Access::Anonymous)?.prepare_with(
        c,
        &v,
        expected,
        Request::DeleteBranch(TOPIC),
        &ACTIVE,
        |contact, scratch| {
            assert_eq!(contact.address(), PUSH);
            Ok(peer(scratch, server))
        },
    )
}

#[test]
fn deleting_a_branch_keeps_tracking_and_honors_server_refusal_and_a_second_clone() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let local = tempfile::tempdir().unwrap();
        let server = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let (dir, remote, second) = (local.path(), server.path(), other.path());
        let (c, old) = clone_branch(dir, remote, format);
        let url = format!("file://{}", remote.display());
        git(second, &["clone", "-q", "--no-local", &url, "."], b"");
        let before = git(dir, &["for-each-ref"], b"");
        let config = fs::read(dir.join(".git/config")).unwrap();
        let denied = plan(&c, remote, &old).unwrap();
        let receipt = denied.receipt();
        assert_eq!(receipt.reference, TOPIC);
        assert_eq!(receipt.before.as_ref(), Some(&old));
        assert_eq!(receipt.after, None);
        assert_eq!(objects(denied.scratch.root()), "");
        git(remote, &["config", "receive.denyDeletes", "true"], b"");
        assert_eq!(publish(denied, &c, remote), Ok(Outcome::Rejected));
        assert_eq!(git(remote, &["rev-parse", TOPIC], b""), old);
        git(remote, &["config", "--unset", "receive.denyDeletes"], b"");

        let stale = plan(&c, remote, &old).unwrap();
        git(
            second,
            &["commit", "--allow-empty", "-qm", "concurrent"],
            b"",
        );
        let new = git(second, &["rev-parse", "HEAD"], b"");
        git(
            second,
            &["push", "-q", "origin", &format!("HEAD:{TOPIC}")],
            b"",
        );
        assert_eq!(publish(stale, &c, remote), Ok(Outcome::Rejected));
        assert_eq!(git(remote, &["rev-parse", TOPIC], b""), new);
        assert_eq!(plan(&c, remote, &old).err(), Some(Mismatch));
        assert_eq!(git(dir, &["for-each-ref"], b""), before);

        git(
            dir,
            &["fetch", "-q", &url, &format!("{TOPIC}:{TRACKING}")],
            b"",
        );
        let approved = plan(&c, remote, &new).unwrap();
        let fetched = git(dir, &["for-each-ref"], b"");
        assert_eq!(publish(approved, &c, remote), Ok(Outcome::Completed));
        assert_eq!(git(remote, &["for-each-ref", TOPIC], b""), "");
        assert_eq!(git(remote, &["rev-parse", "HEAD"], b""), old);
        assert_eq!(git(dir, &["for-each-ref"], b""), fetched);
        assert_eq!(fs::read(dir.join(".git/config")).unwrap(), config);
        assert_eq!(plan(&c, remote, &new).err(), Some(Missing));
    }
}

#[test]
fn missing_ambiguous_or_redirected_tracking_is_rejected_before_contact() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let dir = local.path();
    let (c, oid) = clone_branch(dir, server.path(), "--object-format=sha1");
    let reject = |reference: &str, expected: &str| {
        let v = snapshot::read_for_index(&c).unwrap().version;
        Contact::plan(&c, REMOTE, Direction::Push, Access::Anonymous)
            .unwrap()
            .prepare_with(
                &c,
                &v,
                expected,
                Request::DeleteBranch(reference),
                &ACTIVE,
                |_, _| panic!("ambiguous branch reached transport"),
            )
            .err()
    };
    assert_eq!(reject(TRACKING, &oid), Some(Error::Contact(Unsupported)));
    assert_eq!(
        reject(TOPIC, &"1".repeat(40)),
        Some(Error::Contact(Changed))
    );
    let approved = plan(&c, server.path(), &oid).unwrap();
    let original = fs::read(dir.join(".git/config")).unwrap();
    git(dir, &["config", "remote.team.url", FETCH], b"");
    git(
        dir,
        &[
            "config",
            "remote.team.fetch",
            "+refs/heads/*:refs/remotes/team/*",
        ],
        b"",
    );
    assert_eq!(reject(TOPIC, &oid), Some(Error::Contact(Unsupported)));
    // The added refspec also invalidates the previously pinned snapshot.
    assert_eq!(approved.verify(&c), Err(Error::Contact(Changed)));
    fs::write(dir.join(".git/config"), original).unwrap();
    git(dir, &["update-ref", "-d", TRACKING], b"");
    assert_eq!(reject(TOPIC, &oid), Some(Error::Contact(Changed)));
    git(dir, &["symbolic-ref", TRACKING, "refs/heads/main"], b"");
    assert_eq!(reject(TOPIC, &oid), Some(Error::Contact(Unsupported)));
}

#[test]
fn advertised_symbolic_and_case_aliases_do_not_authorize_branch_deletion() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let remote = server.path();
    let (c, oid) = clone_branch(local.path(), remote, "--object-format=sha1");
    git(remote, &["symbolic-ref", TOPIC, "refs/heads/main"], b"");
    assert_eq!(
        plan(&c, remote, &oid).err(),
        Some(Error::Contact(Unsupported))
    );
    git(remote, &["symbolic-ref", "-d", TOPIC], b"");
    git(remote, &["update-ref", TOPIC, &oid], b"");
    git(remote, &["symbolic-ref", "refs/notes/alias", TOPIC], b"");
    assert_eq!(
        plan(&c, remote, &oid).err(),
        Some(Error::Contact(Unsupported))
    );
    let aliases = format!("{oid}\t{TOPIC}\n{oid}\trefs/heads/Fix/ui\n");
    assert_eq!(
        super::super::super::parse(aliases.as_bytes(), 40, Some(TOPIC)),
        Err(Unsupported)
    );
}
