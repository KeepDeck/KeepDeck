use super::*;

const TARGET: &str = "refs/heads/fix/ui";

fn plan(
    c: &Checkout,
    server: &Path,
    oid: &str,
    merge: &str,
    intent: Intent<'_>,
) -> Result<BranchPlan, BranchError> {
    let v = snapshot::read_for_index(c).unwrap().version;
    contact(c).prepare_branch_with(
        c,
        Branch {
            version: &v,
            branch: "main",
            oid,
            merge,
            intent,
        },
        &ACTIVE,
        |contact, scratch| {
            assert_eq!(contact.address(), PUSH);
            Ok(peer(scratch, server))
        },
    )
}

fn advance(dir: &Path, subject: &str) -> String {
    git(dir, &["commit", "--allow-empty", "-qm", subject], b"");
    git(dir, &["rev-parse", "HEAD"], b"")
}

#[test]
fn creation_and_fast_forward_require_the_exact_advertisement_and_keep_tracking_unchanged() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let local = tempfile::tempdir().unwrap();
        let server = tempfile::tempdir().unwrap();
        let (dir, remote) = (local.path(), server.path());
        let (c, _) = init(dir, remote, format);
        let base = git(dir, &["rev-parse", "HEAD"], b"");
        let create = plan(&c, remote, &base, TARGET, Intent::Normal).unwrap();
        assert_eq!(create.history.before, None);
        let first = create.prepared.unwrap();
        assert_eq!(first.receipt().after.as_ref(), Some(&base));
        assert_eq!(publish(first, &c, remote), Ok(Outcome::Completed));
        assert_eq!(
            git(remote, &["for-each-ref", "--format=%(refname)"], b""),
            TARGET
        );

        let mid = advance(dir, "first");
        let tip = advance(dir, "second");
        let refs = git(dir, &["for-each-ref"], b"");
        let config = fs::read(dir.join(".git/config")).unwrap();
        let stale = plan(&c, remote, &tip, TARGET, Intent::Normal).unwrap();
        assert_eq!(stale.history.outgoing_total, 2);
        // Even an intervening ancestor invalidates the approval.
        let url = format!("file://{}", remote.display());
        git(dir, &["push", "-q", &url, &format!("{mid}:{TARGET}")], b"");
        assert_eq!(
            publish(stale.prepared.unwrap(), &c, remote),
            Ok(Outcome::Rejected)
        );
        assert_eq!(git(remote, &["rev-parse", TARGET], b""), mid);
        let ff = plan(&c, remote, &tip, TARGET, Intent::Update).unwrap();
        assert_eq!(ff.history.outgoing_total, 1);
        assert_eq!(ff.history.outgoing[0].oid, tip);
        let ready = ff.prepared.unwrap();
        assert_eq!(ready.receipt().before.as_ref(), Some(&mid));
        assert_eq!(publish(ready, &c, remote), Ok(Outcome::Completed));
        assert_eq!(git(remote, &["rev-parse", TARGET], b""), tip);
        assert_eq!(git(dir, &["for-each-ref"], b""), refs);
        assert_eq!(fs::read(dir.join(".git/config")).unwrap(), config);
    }
}

#[test]
fn a_disappearing_destination_cannot_redirect_the_push_to_a_nested_branch() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (dir, remote) = (local.path(), server.path());
    let (c, _) = init(dir, remote, "--object-format=sha1");
    let base = git(dir, &["rev-parse", "HEAD"], b"");
    let url = format!("file://{}", remote.display());
    git(dir, &["push", "-q", &url, &format!("HEAD:{TARGET}")], b"");
    let tip = advance(dir, "local");
    let prepare = || {
        plan(&c, remote, &tip, TARGET, Intent::Normal)
            .unwrap()
            .prepared
            .unwrap()
    };
    let approved = prepare();
    let nested = format!("refs/heads/{TARGET}");
    git(remote, &["update-ref", &nested, &base], b"");
    git(remote, &["update-ref", "-d", TARGET], b"");
    assert_eq!(publish(approved, &c, remote), Ok(Outcome::Rejected));
    assert_eq!(git(remote, &["rev-parse", &nested], b""), base);
    assert_eq!(
        plan(&c, remote, &tip, TARGET, Intent::Normal).err(),
        Some(BranchError::Push(Error::Contact(Unsupported)))
    );
    git(remote, &["update-ref", "-d", &nested], b"");
    // The local pack boundary refuses even an empty alternates file.
    // A vanished destination must stop an update before reaching it.
    let alternates = dir.join(".git/objects/info/alternates");
    fs::write(&alternates, b"").unwrap();
    assert_eq!(
        plan(&c, remote, &tip, TARGET, Intent::Update).err(),
        Some(BranchError::Push(Missing))
    );
    fs::remove_file(alternates).unwrap();
    assert_eq!(git(remote, &["for-each-ref"], b""), "");
    let extra = prepare();
    git(
        extra.scratch.root(),
        &["update-ref", "refs/kd/out/extra", &tip],
        b"",
    );
    assert_eq!(publish(extra, &c, remote), Err(Error::Contact(Changed)));
    assert_eq!(
        git(remote, &["for-each-ref", "--format=%(refname)"], b""),
        ""
    );
    let stale = prepare();
    advance(dir, "moved locally");
    assert_eq!(publish(stale, &c, remote), Err(Error::Contact(Changed)));
    assert_eq!(
        git(remote, &["for-each-ref", "--format=%(refname)"], b""),
        ""
    );
}

#[test]
fn force_needs_visible_history_separate_intent_and_an_unchanged_second_clone() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let peer = tempfile::tempdir().unwrap();
    let (dir, remote, second) = (local.path(), server.path(), peer.path());
    let (c, _) = init(dir, remote, "--object-format=sha1");
    let url = format!("file://{}", remote.display());
    let base = git(dir, &["rev-parse", "HEAD"], b"");
    git(dir, &["push", "-q", &url, "HEAD:refs/heads/main"], b"");
    git(second, &["clone", "-q", "--no-local", &url, "."], b"");
    let push_peer = || {
        git(
            second,
            &["push", "-q", "origin", &format!("HEAD:{TARGET}")],
            b"",
        )
    };
    let first = advance(second, "peer");
    push_peer();
    let tip = advance(dir, "local");
    let request = |intent| plan(&c, remote, &tip, TARGET, intent);
    let fetch = || {
        git(
            dir,
            &[
                "fetch",
                "-q",
                &url,
                &format!("{TARGET}:refs/remotes/origin/fix/ui"),
            ],
            b"",
        )
    };
    let database = objects(dir);
    assert_eq!(
        request(Intent::Normal).err(),
        Some(BranchError::NeedFetch(first.clone()))
    );
    assert_eq!(objects(dir), database);
    assert!(!dir.join(".git/FETCH_HEAD").exists());
    fetch();
    let comparison = request(Intent::Update).unwrap();
    assert!(comparison.prepared.is_none());
    assert_eq!(comparison.history.lost[0].oid, first);
    assert_eq!(comparison.history.outgoing[0].oid, tip);
    assert_eq!(
        request(Intent::Force { expected: &base }).err(),
        Some(BranchError::Push(Mismatch))
    );
    let approved = request(Intent::Force { expected: &first }).unwrap();
    assert_eq!(approved.history, comparison.history);
    let latest = advance(second, "concurrent");
    push_peer();
    assert_eq!(
        publish(approved.prepared.unwrap(), &c, remote),
        Ok(Outcome::Rejected)
    );
    assert_eq!(git(remote, &["rev-parse", TARGET], b""), latest);
    fetch();
    let forced = request(Intent::Force { expected: &latest }).unwrap();
    assert_eq!(forced.history.lost_total, 2);
    assert_eq!(forced.history.lost[1].oid, latest);
    assert_eq!(
        publish(forced.prepared.unwrap(), &c, remote),
        Ok(Outcome::Completed)
    );
    assert_eq!(git(remote, &["rev-parse", TARGET], b""), tip);
    assert_eq!(
        git(dir, &["rev-parse", "refs/remotes/origin/fix/ui"], b""),
        latest
    );
}

#[test]
fn a_truncated_list_of_lost_commits_never_authorizes_a_rewrite() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (dir, remote) = (local.path(), server.path());
    let (c, _) = init(dir, remote, "--object-format=sha1");
    let base = git(dir, &["rev-parse", "HEAD"], b"");
    let stream = "commit refs/heads/long\ncommitter Test <test@example.invalid> 1700000000 +0000\ndata 4\nitem\n\n".repeat(257);
    git(dir, &["fast-import", "--quiet"], stream.as_bytes());
    let old = git(dir, &["rev-parse", "long"], b"");
    let url = format!("file://{}", remote.display());
    git(dir, &["push", "-q", &url, &format!("long:{TARGET}")], b"");
    assert_eq!(
        plan(&c, remote, &base, TARGET, Intent::Force { expected: &old }).err(),
        Some(BranchError::Push(Error::Contact(Limit)))
    );
    assert_eq!(git(remote, &["rev-parse", TARGET], b""), old);
}

#[cfg(target_os = "macos")]
#[test]
fn unicode_recomposition_must_not_change_the_approved_destination() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (dir, remote) = (local.path(), server.path());
    let (c, _) = init(dir, remote, "--object-format=sha1");
    let tip = git(dir, &["rev-parse", "HEAD"], b"");
    let name = "refs/heads/fix/e\u{301}";
    match plan(&c, remote, &tip, name, Intent::Normal) {
        Ok(approved) => {
            assert_eq!(
                publish(approved.prepared.unwrap(), &c, remote),
                Ok(Outcome::Completed)
            );
            assert_eq!(
                git(
                    remote,
                    &[
                        "-c",
                        "core.precomposeUnicode=false",
                        "for-each-ref",
                        "--format=%(refname)"
                    ],
                    b""
                ),
                name
            );
        }
        Err(error) => {
            assert_eq!(error, BranchError::Push(Error::Contact(Changed)));
            assert_eq!(git(remote, &["for-each-ref"], b""), "");
        }
    }
}
