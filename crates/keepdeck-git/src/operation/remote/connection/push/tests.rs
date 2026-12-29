use super::super::{tests::peer, Access};
use super::*;
use crate::snapshot;
use crate::support::{self, git};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

mod branch;
mod publish;

const NAME: &str = "release/one";
const FULL: &str = "refs/tags/release/one";
const PUSH: &str = "https://example.invalid/team/publish";
const FETCH: &str = "https://example.invalid/team/read";
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn init(dir: &Path, remote: &Path, format: &str) -> (Checkout, String) {
    git(remote, &["init", "--bare", "-qb", "main", format], b"");
    git(dir, &["init", "-qb", "main", format], b"");
    git(dir, &["remote", "add", "origin", FETCH], b"");
    git(dir, &["remote", "set-url", "--push", "origin", PUSH], b"");
    let tree = support::tree(dir, &[]);
    let commit = git(dir, &["commit-tree", &tree, "-m", "selected"], b"");
    git(dir, &["update-ref", "HEAD", &commit], b"");
    git(dir, &["tag", "-a", NAME, "-m", "selected"], b"");
    let oid = git(dir, &["rev-parse", FULL], b"");
    (Checkout::open(dir).unwrap(), oid)
}

fn contact(c: &Checkout) -> Contact {
    Contact::plan(c, "origin", Direction::Push, Access::Anonymous).unwrap()
}

fn prepare(c: &Checkout, dir: &Path, oid: &str, action: TagAction) -> Result<Prepared, Error> {
    let v = snapshot::read_for_index(c).unwrap().version;
    contact(c).prepare_with(
        c,
        &v,
        oid,
        Request::Tag(NAME, action),
        &ACTIVE,
        |contact, scratch| {
            assert_eq!(contact.address(), PUSH);
            Ok(peer(scratch, dir))
        },
    )
}

fn publish(plan: Prepared, c: &Checkout, dir: &Path) -> Result<Outcome, Error> {
    plan.publish_with(c, &ACTIVE, |contact, scratch| {
        assert_eq!(contact.address(), PUSH);
        Ok(peer(scratch, dir))
    })
}

fn objects(dir: &Path) -> String {
    git(
        dir,
        &[
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname)",
        ],
        b"",
    )
}

#[test]
fn delete_sends_the_selected_decomposed_name_even_with_a_packed_composed_neighbor() {
    let server = tempfile::tempdir().unwrap();
    let dir = server.path();
    git(dir, &["init", "--bare", "-qb", "main"], b"");
    let tree = support::tree(dir, &[]);
    let oid = git(dir, &["commit-tree", &tree, "-m", "shared"], b"");
    let scratch = Scratch::new(oid.len(), &ACTIVE).unwrap();
    for namespace in ["refs/heads", "refs/tags"] {
        let nfd = format!("{namespace}/cafe\u{301}");
        let nfc = format!("{namespace}/café");
        // Exercise send directly. A fresh preview can already see the
        // collision, but it can also appear after approval.
        fs::write(
            dir.join("packed-refs"),
            format!("# pack-refs with: sorted \n{oid} {nfd}\n{oid} {nfc}\n"),
        )
        .unwrap();
        let receipt = Receipt {
            destination: String::new(),
            before: Some(oid.clone()),
            after: None,
            reference: nfd,
        };
        let mut command = peer(&scratch, dir);
        command.args(["-c", "core.precomposeunicode=true"]);
        assert_eq!(send(command, &receipt, &ACTIVE), Outcome::Completed);
        assert_eq!(
            git(dir, &["-c", "core.precomposeunicode=false", "for-each-ref", "--format=%(refname)"], b""),
            nfc
        );
    }
}

#[test]
fn receive_hiding_the_selected_ref_cannot_redirect_a_delete_to_an_alternative() {
    let server = tempfile::tempdir().unwrap();
    let dir = server.path();
    git(dir, &["init", "--bare", "-qb", "main"], b"");
    let tree = support::tree(dir, &[]);
    let oid = git(dir, &["commit-tree", &tree, "-m", "shared"], b"");
    let scratch = Scratch::new(oid.len(), &ACTIVE).unwrap();
    for reference in ["refs/heads/fix/ui", FULL] {
        let receipt = Receipt {
            destination: String::new(),
            before: Some(oid.clone()),
            after: None,
            reference: reference.into(),
        };
        git(dir, &["update-ref", reference, &oid], b"");
        git(dir, &["config", "receive.hideRefs", reference], b"");
        for alias in [
            format!("refs/{reference}"),
            format!("refs/heads/{reference}"),
            format!("refs/tags/{reference}"),
            format!("refs/remotes/{reference}"),
            format!("refs/remotes/{reference}/HEAD"),
        ] {
            git(dir, &["update-ref", &alias, &oid], b"");
            let refs = || git(dir, &["for-each-ref"], b"");
            let before = refs();
            assert_ne!(send(peer(&scratch, dir), &receipt, &ACTIVE), Outcome::Completed);
            assert_eq!(refs(), before, "redirected to {alias}");
            git(dir, &["update-ref", "-d", &alias], b"");
        }
        git(dir, &["update-ref", "-d", reference], b"");
    }
}

#[test]
fn push_only_the_approved_tag_closure_and_delete_only_the_exact_tag() {
    for format in ["--object-format=sha1", "--object-format=sha256"] {
        let local = tempfile::tempdir().unwrap();
        let server = tempfile::tempdir().unwrap();
        let (dir, remote) = (local.path(), server.path());
        let (c, oid) = init(dir, remote, format);
        let closure = objects(dir);
        git(dir, &["tag", "-a", "unrelated", "-m", "private"], b"");
        fs::write(dir.join("private"), "not exported").unwrap();
        git(dir, &["add", "private"], b"");
        git(dir, &["commit", "-qm", "private"], b"");
        git(dir, &["repack", "-ad"], b"");
        git(dir, &["config", "push.followTags", "true"], b"");
        git(dir, &["config", "push.pushOption", "private"], b"");
        let before = git(dir, &["for-each-ref"], b"");
        let plan = prepare(&c, remote, &oid, TagAction::Publish).unwrap();
        let receipt = plan.receipt();
        assert_eq!(receipt.destination, contact(&c).evidence());
        assert_eq!(receipt.reference, FULL);
        assert_eq!(receipt.before, None);
        assert_eq!(receipt.after.as_ref(), Some(&oid));
        assert_eq!(objects(plan.scratch.root()), closure);
        assert_eq!(objects(remote), "");
        assert_eq!(publish(plan, &c, remote), Ok(Outcome::Completed));
        assert_eq!(objects(remote), closure);
        assert_eq!(
            git(remote, &["for-each-ref", "--format=%(refname)"], b""),
            FULL
        );
        assert_eq!(git(remote, &["rev-parse", FULL], b""), oid);
        assert_eq!(
            prepare(&c, remote, &oid, TagAction::Publish).err(),
            Some(AlreadyCurrent)
        );
        let plan = prepare(&c, remote, &oid, TagAction::Delete).unwrap();
        assert_eq!(plan.receipt().before.as_ref(), Some(&oid));
        assert_eq!(plan.receipt().after, None);
        assert_eq!(objects(plan.scratch.root()), "");
        assert_eq!(publish(plan, &c, remote), Ok(Outcome::Completed));
        assert_eq!(git(remote, &["for-each-ref"], b""), "");
        assert_eq!(
            prepare(&c, remote, &oid, TagAction::Delete).err(),
            Some(Missing)
        );
        assert_eq!(git(dir, &["for-each-ref"], b""), before);
    }
}

#[test]
fn tag_review_refuses_symbolic_targets_and_case_folded_directories() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (dir, remote) = (local.path(), server.path());
    let (c, oid) = init(dir, remote, "--object-format=sha1");
    let url = format!("file://{}", remote.display());
    git(dir, &["push", "-q", &url, &format!("{FULL}:refs/tags/Release/other")], b"");
    let reject = |action| {
        assert_eq!(prepare(&c, remote, &oid, action).err(), Some(Error::Contact(Unsupported)));
    };
    reject(TagAction::Publish);
    git(remote, &["update-ref", "-d", "refs/tags/Release/other"], b"");
    let original = "refs/tags/original";
    git(remote, &["update-ref", original, &oid], b"");
    git(remote, &["symbolic-ref", FULL, original], b"");
    reject(TagAction::Delete);
    reject(TagAction::Publish);
    assert_eq!(git(remote, &["symbolic-ref", FULL], b""), original);
    assert_eq!(git(remote, &["rev-parse", original], b""), oid);
}

#[test]
fn a_second_clone_cannot_be_overwritten_even_by_a_previously_approved_delete() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (dir, remote, peer) = (local.path(), server.path(), other.path());
    let (c, oid) = init(dir, remote, "--object-format=sha1");
    let url = format!("file://{}", remote.display());
    git(peer, &["clone", "-q", "--no-local", &url, "."], b"");
    git(peer, &["commit", "--allow-empty", "-qm", "other"], b"");
    let foreign = git(peer, &["rev-parse", "HEAD"], b"");
    let race = || {
        git(
            peer,
            &["push", "-q", "--force", "origin", &format!("HEAD:{FULL}")],
            b"",
        )
    };
    let plan = prepare(&c, remote, &oid, TagAction::Publish).unwrap();
    race();
    assert_eq!(publish(plan, &c, remote), Ok(Outcome::Rejected));
    assert_eq!(git(remote, &["rev-parse", FULL], b""), foreign);
    for action in [TagAction::Publish, TagAction::Delete] {
        assert_eq!(prepare(&c, remote, &oid, action).err(), Some(Mismatch));
    }
    git(peer, &["push", "-q", "origin", &format!(":{FULL}")], b"");
    let plan = prepare(&c, remote, &oid, TagAction::Publish).unwrap();
    assert_eq!(publish(plan, &c, remote), Ok(Outcome::Completed));
    let deletion = prepare(&c, remote, &oid, TagAction::Delete).unwrap();
    race();
    assert_eq!(publish(deletion, &c, remote), Ok(Outcome::Rejected));
    assert_eq!(git(remote, &["rev-parse", FULL], b""), foreign);
}

#[test]
fn policies_and_target_changes_block_a_second_contact() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (dir, remote) = (local.path(), server.path());
    let (c, oid) = init(dir, remote, "--object-format=sha1");
    let plan = prepare(&c, remote, &oid, TagAction::Publish).unwrap();
    let hook = dir.join(".git/hooks/pre-push");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\ntouch .git/ran\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(plan.verify(&c), Err(Hooks));
    assert!(!dir.join(".git/ran").exists());
    fs::remove_file(hook).unwrap();
    git(dir, &["config", "push.gpgSign", "if-asked"], b"");
    assert_eq!(plan.verify(&c), Err(Signing));
    git(dir, &["config", "--unset", "push.gpgSign"], b"");
    git(dir, &["remote", "set-url", "--push", "origin", FETCH], b"");
    assert_eq!(plan.verify(&c), Err(Error::Contact(Changed)));
    git(dir, &["remote", "set-url", "--push", "origin", PUSH], b"");
    git(dir, &["tag", "-fa", NAME, "-m", "other"], b"");
    assert_eq!(publish(plan, &c, remote), Err(Error::Contact(Changed)));
    assert_eq!(git(remote, &["for-each-ref"], b""), "");
}

#[test]
fn a_lost_acknowledgement_is_unknown_even_if_the_server_updated_the_ref() {
    let local = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (dir, remote) = (local.path(), server.path());
    let (c, oid) = init(dir, remote, "--object-format=sha1");
    let plan = prepare(&c, remote, &oid, TagAction::Publish).unwrap();
    let receipt = plan.receipt();
    let wrapper = remote.join("receive");
    fs::write(
        &wrapper,
        "#!/bin/sh\n/usr/bin/git receive-pack \"$@\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let result = plan.publish_with(&c, &ACTIVE, |_, scratch| {
        let mut git = peer(scratch, remote);
        git.arg("-c")
            .arg(format!("remote.peer.receivepack='{}'", wrapper.display()));
        Ok(git)
    });
    assert_eq!(result, Ok(Outcome::Unknown));
    let check = contact(&c);
    assert_eq!(check.evidence(), receipt.destination);
    let observed = check
        .inspect_with(&c, &ACTIVE, None, |_, scratch| Ok(peer(scratch, remote)))
        .unwrap();
    assert_eq!(observed.get(&receipt.reference), receipt.after.as_ref());
    let source = "refs/kd/out/release/one";
    let renamed = format!("To peer\n*\t{source}:refs/tags/Release/one\t[new tag]\nDone\n");
    assert_eq!(outcome(&receipt, true, renamed.as_bytes()), Outcome::Unknown);
    let reply = format!("To peer\n=\t{source}:{FULL}\t[up to date]\nDone\n");
    assert_eq!(outcome(&receipt, true, reply.as_bytes()), Outcome::Unknown);
    let incomplete = format!("To peer\n!\t{source}:{FULL}\t[remote failure] (missing status)\nDone\n");
    assert_eq!(
        outcome(&receipt, false, incomplete.as_bytes()),
        Outcome::Unknown
    );
}
