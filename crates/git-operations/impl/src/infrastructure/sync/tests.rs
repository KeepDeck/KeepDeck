use super::*;
use crate::infrastructure::tests::git;
use std::path::Path;

const A: &str = "https://a.example.invalid/owner/project";
const B: &str = "https://b.example.invalid/owner/project";
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn init(dir: &Path) -> Pin {
    git(dir, &["init", "-q", "-b", "main"], b"");
    git(dir, &["commit", "--allow-empty", "-qm", "root"], b"");
    let pin = Pin::default();
    pin.checkout.set(Checkout::open(dir).unwrap()).unwrap();
    pin
}

fn prefs() -> GitSyncPreferences {
    GitSyncPreferences {
        remote: None,
        pull: GitSyncStrategy::FfOnly,
        access: vec![],
    }
}

fn observed(pin: &Pin) -> GitSnapshot {
    let storage = tempfile::tempdir().unwrap();
    let journal = journal::Journal::with_roots(
        storage.path().join("journal"),
        Arc::new(crate::domain::Roots::default),
    );
    crate::infrastructure::snapshot::read(pin, Some(&journal), "scope".into(), true, None).unwrap()
}

fn catalog(pin: &Pin, preferences: GitSyncPreferences) -> GitSyncOptions {
    let version = observed(pin).version;
    let Observed::SyncOptions(offers) =
        options(pin, "scope".into(), version, preferences, &ACTIVE).unwrap()
    else {
        panic!()
    };
    offers.options.clone()
}

#[test]
fn local_options_select_only_a_unique_or_explicit_source_and_pin_each_access() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let run = |args: &[&str]| git(dir, args, b"");
    assert!(catalog(&pin, prefs()).fetch.is_empty());
    run(&["remote", "add", "one", A]);
    let first = catalog(&pin, prefs());
    assert_eq!(first.fetch.iter().filter(|o| o.primary).count(), 1);
    assert!(first
        .fetch
        .iter()
        .any(|o| o.primary && o.access == GitAccess::Anonymous && o.address == A));
    assert!(first.fetch_all.is_none());
    run(&["remote", "add", "two", B]);
    let ambiguous = catalog(&pin, prefs());
    assert!(!ambiguous.fetch.iter().any(|o| o.primary));
    assert!(ambiguous.pull.is_empty());
    assert!(ambiguous.fetch_all.is_some());
    run(&["config", "branch.main.remote", "two"]);
    run(&["config", "branch.main.merge", "refs/heads/main"]);
    assert!(catalog(&pin, prefs())
        .fetch
        .iter()
        .any(|o| o.primary && o.remote == "two"));
    let mut preferences = prefs();
    preferences.remote = Some("one".into());
    preferences.access.push(GitSyncAccess {
        remote: "one".into(),
        address: B.into(),
        direction: GitDirection::Fetch,
        access: GitAccess::SystemCredentials,
    });
    let chosen = catalog(&pin, preferences.clone());
    assert!(chosen.pull.iter().any(|o| o.primary
        && o.remote == "two"
        && o.reference.as_deref() == Some("refs/heads/main")
        && chosen.fetch.iter().all(|f| f.intent_id != o.intent_id)));
    assert!(chosen
        .fetch
        .iter()
        .any(|o| o.primary && o.remote == "one" && o.access == GitAccess::Anonymous));
    preferences.access[0].address = A.into();
    preferences.access[0].direction = GitDirection::Push;
    assert!(!catalog(&pin, preferences.clone())
        .fetch
        .iter()
        .any(|o| o.primary && o.access == GitAccess::SystemCredentials));
    preferences.access[0].direction = GitDirection::Fetch;
    let granted = catalog(&pin, preferences);
    if granted
        .fetch
        .iter()
        .any(|o| o.remote == "one" && o.access == GitAccess::SystemCredentials)
    {
        assert!(granted
            .fetch
            .iter()
            .any(|o| o.primary && o.remote == "one" && o.access == GitAccess::SystemCredentials));
    }
}

#[test]
fn only_the_current_upstream_and_its_matching_push_address_can_be_primary() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["remote", "add", "one", A]);
    run(&["remote", "add", "two", B]);
    let initial = catalog(&pin, prefs());
    assert!(!initial.push.is_empty());
    assert!(initial.push.iter().all(|o| !o.primary
        && o.reason == Some(GitSyncReason::Publish)
        && o.reference.as_deref() == Some("refs/heads/main")));
    run(&["config", "branch.main.remote", "two"]);
    run(&["config", "branch.main.merge", "refs/heads/main"]);
    run(&["update-ref", "refs/remotes/two/main", "HEAD"]);
    let tracked = catalog(&pin, prefs());
    assert_eq!(tracked.push.iter().filter(|o| o.primary).count(), 1);
    assert!(tracked.push.iter().any(|o| o.primary
        && o.remote == "two"
        && o.access == GitAccess::Anonymous
        && o.address == B));
    run(&["config", "branch.main.pushRemote", "one"]);
    assert!(!catalog(&pin, prefs()).push.iter().any(|o| o.primary));
    run(&["config", "--unset", "branch.main.pushRemote"]);
    run(&["remote", "set-url", "--push", "two", A]);
    let redirected = catalog(&pin, prefs());
    assert!(redirected.push.iter().any(|o| o.remote == "two"
        && o.address == A
        && !o.primary
        && o.reason == Some(GitSyncReason::DifferentAddress)));
    run(&["config", "--unset", "remote.two.pushurl"]);
    run(&["config", "branch.main.merge", "refs/heads/trunk"]);
    run(&["update-ref", "refs/remotes/two/trunk", "HEAD"]);
    let other = catalog(&pin, prefs());
    assert!(other.push.iter().any(|o| o.remote == "two"
        && o.reference.as_deref() == Some("refs/heads/trunk")
        && !o.primary
        && o.reason == Some(GitSyncReason::DifferentBranch)));
    run(&["checkout", "--detach", "-q"]);
    let detached = catalog(&pin, prefs());
    assert!(detached.push.is_empty() && detached.pull.is_empty());
}

fn downloaded(pin: &Pin, tip: &str, changes: Vec<GitTrackingChange>) -> GitContact {
    let checkout = pin.checkout.get().unwrap();
    let before = read(checkout).unwrap();
    let contact = GitContact {
        purpose: GitContactPurpose::Pull {
            reference: "refs/heads/trunk".into(),
        },
        scope: "scope".into(),
        name: "one".into(),
        token: id(),
        version: before.version.clone(),
        direction: GitDirection::Fetch,
        access: GitAccess::Anonymous,
        address: A.into(),
    };
    let fetch = GitFetchPlan {
        scope: contact.scope.clone(),
        version: contact.version.clone(),
        name: contact.name.clone(),
        token: id(),
        contact: contact.token.clone(),
        heads: 1,
        prune: false,
        changes,
        tip: Some(tip.to_owned()),
    };
    install(
        pin,
        Prepared {
            configuration: Available::configuration(checkout).unwrap(),
            contacts: BTreeMap::new(),
            previous: Some((before, Arc::new(fetch))),
        },
        &ACTIVE,
    )
    .unwrap();
    contact
}

#[test]
fn pull_rebase_keeps_publication_evidence_from_before_the_fetch() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["remote", "add", "one", A]);
    run(&["config", "branch.main.remote", "one"]);
    run(&["config", "branch.main.merge", "refs/heads/trunk"]);
    let tracking = "refs/remotes/one/trunk";
    run(&["config", "core.logAllRefUpdates", "false"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.invalid"]);
    let base = run(&["rev-parse", "HEAD"]);
    let tip = run(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "server"]);
    std::fs::write(dir.join("local"), b"local").unwrap();
    run(&["add", "local"]);
    run(&["commit", "-qm", "local"]);
    let head = run(&["rev-parse", "HEAD"]);
    let remote = tempfile::tempdir().unwrap();
    let path = remote.path().to_str().unwrap();
    git(remote.path(), &["init", "-q", "--bare", "-b", "trunk"], b"");
    run(&["push", path, &format!("{tip}:refs/heads/trunk")]);
    let storage = tempfile::tempdir().unwrap();
    let reopen = || {
        journal::Journal::with_roots(
            storage.path().join("journal"),
            Arc::new(crate::domain::Roots::default),
        )
    };
    let checkout = pin.checkout.get().unwrap();
    run(&["update-ref", tracking, &head]);
    let first = downloaded(
        &pin,
        &tip,
        vec![GitTrackingChange {
            reference: tracking.into(),
            old: Some(head.clone()),
            new: Some(tip.clone()),
        }],
    );
    // The local Fetch records displaced history before replacing the ref.
    reopen()
        .remember(checkout, Some(vec![head.clone()]))
        .unwrap();
    run(&["fetch", path, &format!("+refs/heads/trunk:{tracking}")]);
    assert!(!dir.join(".git/logs").join(tracking).exists());
    for contact in
        std::iter::once(first).chain(std::iter::once_with(|| downloaded(&pin, &tip, vec![])))
    {
        let reply = integrate(
            &pin,
            &contact,
            GitIntegrationKind::Rebase,
            &ACTIVE,
            &reopen(),
        );
        assert!(
            matches!(reply, Ok(Observed::Approved(Approval::Integration(p)))
            if p.relation == GitRelation::Diverged && p.published)
        );
        assert_eq!(run(&["rev-parse", tracking]), tip);
        assert_eq!(run(&["rev-parse", "HEAD"]), head);
        assert_eq!(run(&["status", "--porcelain"]), "");
    }
    let request = GitPlanRequest {
        version: read(checkout).unwrap().version,
        kind: GitIntegrationKind::Rebase,
        target: tip.clone(),
        reference: Some(tracking.into()),
        mainline: None,
        rewrite: None,
        attempt: 0,
    };
    assert!(matches!(crate::infrastructure::integration::preview(
        &pin, "scope".into(), crate::domain::Preview::Integration(request), &ACTIVE, &reopen(), None),
        Ok(Observed::Approved(Approval::Integration(p))) if p.published));
    let private = run(&[
        "commit-tree",
        "HEAD^{tree}",
        "-p",
        &base,
        "-m",
        "unpublished",
    ]);
    run(&["update-ref", "HEAD", &private]);
    let journal = reopen();
    let contact = downloaded(&pin, &tip, vec![]);
    let Ok(Observed::Approved(Approval::Integration(plan))) = integrate(
        &pin,
        &contact,
        GitIntegrationKind::Rebase,
        &ACTIVE,
        &journal,
    ) else {
        panic!()
    };
    assert!(!plan.published);
    assert_eq!(
        crate::infrastructure::integration::run(checkout, &plan, &journal),
        Ok(keepdeck_git::operation::control::Outcome::Completed)
    );
    assert_eq!(run(&["rev-parse", "HEAD^"]), tip);
    assert_eq!(run(&["show", "HEAD:local"]), "local");
    assert_eq!(git(remote.path(), &["rev-parse", "HEAD"], b""), tip);
}

#[test]
fn push_evidence_protects_the_whole_series_even_when_tracking_never_moved() {
    use keepdeck_git::operation::remote::connection::push;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let checkout = pin.checkout.get().unwrap();
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["remote", "add", "one", A]);
    run(&["config", "branch.main.remote", "one"]);
    run(&["config", "branch.main.merge", "refs/heads/trunk"]);
    let tracking = "refs/remotes/one/trunk";
    let base = run(&["rev-parse", "HEAD"]);
    let remote = tempfile::tempdir().unwrap();
    let path = remote.path().to_str().unwrap();
    git(remote.path(), &["init", "-q", "--bare", "-b", "trunk"], b"");
    run(&["push", path, "HEAD:refs/heads/trunk"]);
    let server = run(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "server"]);
    run(&["update-ref", tracking, &base]);
    run(&["commit", "--allow-empty", "-qm", "first"]);
    let first = run(&["rev-parse", "HEAD"]);
    run(&["commit", "--allow-empty", "-qm", "second"]);
    let tip = run(&["rev-parse", "HEAD"]);
    let storage = tempfile::tempdir().unwrap();
    let reopen = || {
        journal::Journal::with_roots(
            storage.path().join("journal"),
            Arc::new(crate::domain::Roots::default),
        )
    };
    let journal = reopen();
    let push = || {
        journal
            .begin_push(
                checkout,
                id(),
                "one",
                push::Receipt {
                    reference: "refs/heads/trunk".into(),
                    destination: "d".repeat(64),
                    before: Some(base.clone()),
                    after: Some(tip.clone()),
                },
                &read(checkout).unwrap().refs.unwrap(),
            )
            .unwrap()
    };
    let pending = push();
    let published = || {
        let version = read(checkout).unwrap().version;
        let plan = keepdeck_git::operation::plan::preview(
            checkout,
            &version,
            keepdeck_git::operation::plan::Kind::Rebase,
            &server,
            None,
        )
        .unwrap();
        reopen()
            .published(checkout, keepdeck_git::operation::plan::Kind::Rebase, &plan)
            .unwrap()
    };
    run(&["branch", "peer", &server]);
    assert!(published());
    pending.finish_push(false).unwrap();
    assert!(!published());
    let accepted = push();
    run(&["push", path, "HEAD:refs/heads/trunk"]);
    accepted.finish_push(true).unwrap();
    assert_eq!(run(&["rev-parse", tracking]), base);
    run(&["push", path, "+peer:refs/heads/trunk"]);
    run(&["fetch", path, &format!("+refs/heads/trunk:{tracking}")]);
    for local in [&tip, &first] {
        run(&["update-ref", "HEAD", local]);
        let contact = downloaded(&pin, &server, vec![]);
        assert!(
            matches!(integrate(&pin, &contact, GitIntegrationKind::Rebase, &ACTIVE, &reopen()),
            Ok(Observed::Approved(Approval::Integration(p))) if p.published)
        );
        assert_eq!(run(&["rev-parse", "HEAD"]), *local);
    }
    assert_eq!(git(remote.path(), &["rev-parse", "HEAD"], b""), server);
}

#[test]
fn push_evidence_survives_gc_without_blocking_an_unrelated_worktree() {
    use keepdeck_git::operation::{plan, remote::connection::push};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let checkout = pin.checkout.get().unwrap();
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.invalid"]);
    let base = run(&["rev-parse", "HEAD"]);
    let mut stream = String::new();
    for n in 1..=260 {
        stream.push_str(&format!(
            "commit refs/heads/topic\ncommitter Test <test@example.invalid> {n} +0000\ndata 2\nc\n"
        ));
        if n == 1 {
            stream.push_str(&format!("from {base}\n"));
        }
        stream.push_str(&format!(
            "M 100644 inline topic\ndata {}\n{n}\n",
            n.to_string().len()
        ));
    }
    git(dir, &["fast-import", "--quiet"], stream.as_bytes());
    let tip = run(&["rev-parse", "topic"]);
    run(&["branch", "survivor", "topic~259"]);
    let remote = tempfile::tempdir().unwrap();
    let path = remote.path().to_str().unwrap();
    git(remote.path(), &["init", "--bare", "-q", "-b", "trunk"], b"");
    let storage = tempfile::tempdir().unwrap();
    let reopen = || {
        journal::Journal::with_roots(
            storage.path().join("journal"),
            Arc::new(crate::domain::Roots::default),
        )
    };
    let journal = reopen();
    let pending = journal
        .begin_push(
            checkout,
            id(),
            "one",
            push::Receipt {
                reference: "refs/heads/trunk".into(),
                destination: "d".repeat(64),
                before: None,
                after: Some(tip.clone()),
            },
            &read(checkout).unwrap().refs.unwrap(),
        )
        .unwrap();
    run(&["push", path, "topic:refs/heads/trunk"]);
    pending.finish_push(true).unwrap();
    run(&["merge", "--squash", "topic"]);
    run(&["commit", "-qm", "squashed"]);
    run(&["push", path, "+main:refs/heads/trunk"]);
    run(&["branch", "-D", "topic"]);
    run(&["reflog", "expire", "--expire=now", "--all"]);
    run(&["gc", "--prune=now"]);
    assert_eq!(
        git(dir, &["cat-file", "--batch-check"], tip.as_bytes()),
        format!("{tip} missing")
    );
    let linked = storage.path().join("linked");
    run(&[
        "worktree",
        "add",
        "-qb",
        "private",
        linked.to_str().unwrap(),
        &base,
    ]);
    let other = Checkout::open(&linked).unwrap();
    std::fs::write(linked.join("new"), "private").unwrap();
    git(&linked, &["add", "new"], b"");
    git(&linked, &["commit", "-qm", "private"], b"");
    let target = run(&["rev-parse", "main"]);
    let preview = |c: &Checkout| {
        let version = read(c).unwrap().version;
        let p = plan::preview(
            c,
            &version,
            plan::Kind::Rebase,
            &target,
            Some("refs/heads/main"),
        )
        .unwrap();
        let published = reopen().published(c, plan::Kind::Rebase, &p).unwrap();
        (p, version, published)
    };
    let (p, version, published) = preview(&other);
    assert!(!published);
    assert_eq!(
        keepdeck_git::operation::start::run(
            &other,
            &version,
            plan::Kind::Rebase,
            published,
            Some("refs/heads/main"),
            &p
        ),
        Ok(keepdeck_git::operation::control::Outcome::Completed)
    );
    assert_eq!(git(&linked, &["rev-parse", "HEAD^"], b""), target);
    run(&["checkout", "-q", "survivor"]);
    assert!(preview(checkout).2);
}

#[test]
fn removing_tracking_keeps_evidence_for_later_replays() {
    use crate::infrastructure::remote;
    use keepdeck_git::operation::plan;
    for action in [
        GitRemoteAction::Remove { name: "one".into() },
        GitRemoteAction::SetUrl {
            name: "one".into(),
            url: B.into(),
            push: None,
        },
        GitRemoteAction::ForgetTracking {
            remote: "one".into(),
            merge: "refs/heads/trunk".into(),
        },
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let pin = init(dir);
        let checkout = pin.checkout.get().unwrap();
        let run = |args: &[&str]| git(dir, args, b"");
        run(&["remote", "add", "one", A]);
        run(&["branch", "peer"]);
        run(&["commit", "--allow-empty", "-qm", "published"]);
        run(&["update-ref", "refs/remotes/one/trunk", "HEAD"]);
        let target = run(&["commit-tree", "HEAD^{tree}", "-p", "peer", "-m", "server"]);
        run(&["update-ref", "refs/heads/peer", &target]);
        let storage = tempfile::tempdir().unwrap();
        let journal = journal::Journal::with_roots(
            storage.path().join("journal"),
            Arc::new(crate::domain::Roots::default),
        );
        let request = GitRemoteRequest {
            version: read(checkout).unwrap().version,
            action,
            attempt: 0,
        };
        let Observed::Approved(Approval::Remote(remote)) =
            remote::preview(&pin, "scope".into(), request, &ACTIVE).unwrap()
        else {
            panic!()
        };
        assert_eq!(
            remote::run(checkout, &remote, &journal),
            Ok(keepdeck_git::operation::control::Outcome::Completed)
        );
        let version = read(checkout).unwrap().version;
        let p = plan::preview(checkout, &version, plan::Kind::Rebase, &target, None).unwrap();
        assert!(!p.published);
        assert!(journal.published(checkout, plan::Kind::Rebase, &p).unwrap());
    }
}

#[test]
fn pull_checks_the_downloaded_tip_configuration_and_worktree_before_integration() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["remote", "add", "one", A]);
    run(&["config", "branch.main.remote", "one"]);
    run(&["config", "branch.main.merge", "refs/heads/trunk"]);
    let tracking = "refs/remotes/one/trunk";
    let tip = run(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "next"]);
    run(&["update-ref", tracking, &tip]);
    let journal =
        journal::Journal::with_roots(dir.join("journal"), Arc::new(crate::domain::Roots::default));
    // Transport has already advertised the tracking tip without moving it.
    let incoming = || downloaded(&pin, &tip, vec![]);
    let preview =
        |plan: &GitContact| integrate(&pin, plan, GitIntegrationKind::Merge, &ACTIVE, &journal);
    assert!(
        matches!(preview(&incoming()),Ok(Observed::Approved(Approval::Integration(p)))
        if p.relation==GitRelation::FastForward && p.target==tip && p.reference.as_deref()==Some(tracking))
    );
    let contact = incoming();
    run(&["update-ref", tracking, "HEAD"]);
    assert_eq!(preview(&contact), Err(Stale));
    run(&["update-ref", tracking, &tip]);
    let contact = incoming();
    run(&["remote", "set-url", "one", B]);
    assert_eq!(preview(&contact), Err(Stale));
    run(&["remote", "set-url", "one", A]);
    let path = dir.join("local");
    std::fs::write(&path, b"local edit").unwrap();
    run(&["add", "local"]);
    std::fs::write(&path, b"unstaged").unwrap();
    assert_eq!(preview(&incoming()), Err(GitFailure::OperationDirty));
    let head = run(&["rev-parse", "HEAD"]);
    let local = run(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "ahead"]);
    run(&["update-ref", tracking, &head]);
    for current in [&head, &local] {
        run(&["update-ref", "HEAD", current]);
        let before = read(pin.checkout.get().unwrap()).unwrap();
        assert!(matches!(preview(&downloaded(&pin, &head, vec![])),
            Ok(Observed::Approved(Approval::Integration(p))) if p.relation == GitRelation::Current));
        assert_eq!(before, read(pin.checkout.get().unwrap()).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"unstaged");
        assert_eq!(run(&["show", ":local"]), "local edit");
    }
}

#[test]
fn old_catalog_source_cannot_replace_the_contacts_for_a_running_command() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    git(dir, &["remote", "add", "one", A], b"");
    let old_snapshot = observed(&pin);
    let old_source = pin.sync_source.lock().unwrap().clone().unwrap();
    assert_eq!(observed(&pin).version, old_snapshot.version);
    let new_source = pin.sync_source.lock().unwrap().clone().unwrap();
    let prepared = || Prepared {
        configuration: 0,
        contacts: BTreeMap::new(),
        previous: None,
    };
    let head = git(dir, &["rev-parse", "HEAD"], b"");
    let running = downloaded(&pin, &head, vec![]);
    assert_eq!(install_options(&pin, &old_source, prepared(), &ACTIVE), Err(Stale));
    assert_eq!(
        install_options(&pin, &new_source, prepared(), &AtomicBool::new(true)),
        Err(RemoteCancelled)
    );
    let held = pin.sync.lock().unwrap();
    assert_eq!(held.as_ref().unwrap().previous.as_ref().unwrap().1.contact, running.token);
}

#[test]
fn options_reject_a_changed_branch_tracking_tip_or_operation_until_the_next_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let run = |args: &[&str]| git(dir, args, b"");
    run(&["remote", "add", "one", A]);
    run(&["config", "branch.main.remote", "one"]);
    run(&["config", "branch.main.merge", "refs/heads/main"]);
    let snapshot = observed(&pin);
    let request = |version: &str| options(&pin, "scope".into(), version.to_owned(), prefs(), &ACTIVE);
    assert!(matches!(request(&snapshot.version), Ok(Observed::SyncOptions(offers))
        if !offers.options.pull.is_empty()));
    run(&["update-ref", "refs/remotes/one/main", "HEAD"]);
    assert_eq!(request(&snapshot.version), Err(Stale));
    let tracked = observed(&pin);
    assert_eq!(request(&snapshot.version), Err(Stale));
    assert!(request(&tracked.version).is_ok());
    run(&["switch", "-c", "other"]);
    assert_eq!(request(&tracked.version), Err(Stale));
    let other = observed(&pin);
    assert!(matches!(request(&other.version), Ok(Observed::SyncOptions(offers))
        if offers.options.pull.is_empty()));
    let head = run(&["rev-parse", "HEAD"]);
    std::fs::write(dir.join(".git/MERGE_HEAD"), format!("{head}\n")).unwrap();
    assert_eq!(request(&other.version), Err(Stale));
    assert_eq!(request(&observed(&pin).version), Err(GitFailure::Busy));
}

#[test]
fn options_check_the_exact_name_of_a_packed_upstream() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let run = |args: &[&str]| git(dir, args, b"");
    let merge = "refs/heads/cafe\u{301}";
    let tracking = "refs/remotes/one/cafe\u{301}";
    run(&["remote", "add", "one", A]);
    run(&["config", "branch.main.remote", "one"]);
    run(&[
        "-c",
        "core.precomposeunicode=false",
        "config",
        "branch.main.merge",
        merge,
    ]);
    run(&["config", "core.precomposeunicode", "true"]);
    let head = run(&["rev-parse", "HEAD"]);
    let pack = |reference: &str| {
        std::fs::write(dir.join(".git/packed-refs"), format!("{head} {reference}\n")).unwrap();
    };
    pack(tracking);
    let snapshot = observed(&pin);
    let request = || {
        options(&pin, "scope".into(), snapshot.version.clone(), prefs(), &ACTIVE)
    };
    let Observed::SyncOptions(offers) = request().unwrap() else {
        panic!()
    };
    assert!(offers.options.fetch.iter().any(|offer| offer.primary));
    assert!(offers
        .options
        .pull
        .iter()
        .any(|offer| offer.primary && offer.reference.as_deref() == Some(merge)));

    pack("refs/remotes/one/caf\u{e9}");
    assert_eq!(request(), Err(Stale));
}

#[test]
fn reconfigured_contacts_are_retired_before_transport() {
    for settings in [
        ["config", "branch.main.merge", "refs/heads/another"].as_slice(),
        ["remote", "set-url", "one", "file:///unsupported"].as_slice(),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let pin = init(dir);
        git(dir, &["remote", "add", "one", A], b"");
        git(dir, &["config", "branch.main.remote", "one"], b"");
        git(dir, &["config", "branch.main.merge", "refs/heads/main"], b"");
        let offers = catalog(&pin, prefs());
        let contact = offers.fetch.iter().find(|o| o.primary).unwrap();
        let plan = GitContact {
            purpose: GitContactPurpose::Fetch,
            scope: offers.scope,
            version: offers.version,
            token: contact.intent_id.clone(),
            name: contact.remote.clone(),
            direction: GitDirection::Fetch,
            access: contact.access,
            address: contact.address.clone(),
        };
        git(dir, settings, b"");
        assert_eq!(
            options(&pin, plan.scope.clone(), plan.version.clone(), prefs(), &ACTIVE),
            Err(Stale)
        );
        let journal = journal::Journal::with_roots(dir.join("journal"), Arc::new(crate::domain::Roots::default));
        let slot = contact::Slot::default();
        assert_eq!(
            inspect(
                &pin,
                &plan,
                &ACTIVE,
                slot.clone(),
                &journal,
                Direct::Fetch { more: false }
            ),
            Err(Stale)
        );
        assert!(slot.lock().unwrap().is_none());
        assert!(!dir.join("journal").exists());
    }
}

#[test]
fn a_second_source_accepts_only_the_expected_tracking_changes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pin = init(dir);
    let checkout = pin.checkout.get().unwrap();
    git(dir, &["remote", "add", "one", A], b"");
    let name = "refs/remotes/one/main";
    git(dir, &["update-ref", name, "HEAD"], b"");
    git(dir, &["symbolic-ref", "refs/remotes/one/HEAD", name], b"");
    let before = read(checkout).unwrap();
    let next = git(dir, &["commit-tree", "HEAD^{tree}", "-p", "HEAD"], b"new");
    let plan = GitFetchPlan {
        scope: "scope".into(),
        version: before.version.clone(),
        token: id(),
        name: "one".into(),
        heads: 1,
        tip: None,
        prune: false,
        changes: vec![GitTrackingChange {
            reference: name.into(),
            old: before.status.oid.clone(),
            new: Some(next.clone()),
        }],
        contact: id(),
    };
    git(dir, &["update-ref", name, &next], b"");
    assert_eq!(
        follows(before.clone(), &plan, &read(checkout).unwrap()),
        Ok(())
    );
    git(dir, &["branch", "unrelated"], b"");
    assert_eq!(follows(before, &plan, &read(checkout).unwrap()), Err(Stale));
}
