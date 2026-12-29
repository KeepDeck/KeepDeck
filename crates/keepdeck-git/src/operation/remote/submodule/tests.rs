use super::*;
use crate::support::git;
use std::{fs, path::Path};

const URL: &str = "https://example.invalid/team/repo.git";

fn link(root: &Path, oid: &str) {
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{oid},lib"),
        ],
        b"",
    );
}

fn commit(root: &Path, body: &[u8]) -> String {
    fs::write(root.join("tracked"), body).unwrap();
    git(root, &["add", "tracked"], b"");
    git(root, &["commit", "-qm", "module"], b"");
    git(root, &["rev-parse", "HEAD"], b"")
}

fn selection(oid: &str, current: Option<String>) -> Selection {
    Selection {
        path: b"lib".to_vec(),
        index: oid.into(),
        current,
    }
}

fn plan(c: &Checkout, sel: Selection) -> Result<Download, Error> {
    let version = snapshot::read(c, true).unwrap().version;
    contact(c, &version, sel, None)
}

fn receive(c: &Checkout, request: Download, server: &Path, stop: bool) -> Result<Prepared, Error> {
    request.fetch_with(c, &AtomicBool::new(stop), |peer, oid, cancel| {
        peer.gitlink_with(oid, cancel, |_, client| {
            Ok(connection::tests::peer(client, server))
        })
    })
}

fn parent_repo(root: &Path, target: &str, url: &str) -> Checkout {
    git(root, &["init", "-qb", "main"], b"");
    fs::write(
        root.join(".gitmodules"),
        format!("[submodule \"vendor/lib\"]\n path = lib\n url = {url}\n"),
    )
    .unwrap();
    git(root, &["add", ".gitmodules"], b"");
    link(root, target);
    git(root, &["commit", "-qm", "parent"], b"");
    Checkout::open(root).unwrap()
}

#[test]
fn local_update_accepts_only_the_relative_registration_resolved_by_git() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let lib = root.join("lib");
    fs::create_dir(&lib).unwrap();
    git(&lib, &["init", "-qb", "main"], b"");
    let oid = commit(&lib, b"target");
    let old = commit(&lib, b"old");
    let c = parent_repo(root, &oid, "../lib.git");
    git(root, &["remote", "add", "origin", URL], b"");
    git(root, &["submodule", "init", "--", "lib"], b"");
    let key = "submodule.vendor/lib.url";
    let expected = "https://example.invalid/team/lib.git";
    assert_eq!(git(root, &["config", key], b""), expected);
    let request = || {
        let version = snapshot::read(&c, true).unwrap().version;
        preview(&c, &version, selection(&oid, Some(old.clone())))
    };
    let stale = request().unwrap();
    git(
        root,
        &["config", key, "https://example.invalid/other.git"],
        b"",
    );
    assert!(matches!(request(), Err(Error::Unsupported)));
    assert!(stale.publish(&c).is_err());
    assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), old);
    git(root, &["config", key, expected], b"");
    git(root, &["remote", "add", "peer", "git@example.invalid:t/r"], b"");
    git(root, &["config", "branch.main.remote", "peer"], b"");
    assert!(matches!(request(), Err(Error::Unsupported)));
    git(root, &["config", key, "git@example.invalid:t/lib.git"], b"");
    assert_eq!(request().unwrap().publish(&c), Ok(Outcome::Completed));
    assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), oid);
}

#[test]
fn init_registers_an_absorbed_module_at_the_indexed_ancestor_only_after_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let original = tmp.path().join("parent");
    fs::create_dir(&original).unwrap();
    let (root, remote) = (original.as_path(), server.path());
    git(remote, &["init", "-qb", "main"], b"");
    let oid = commit(remote, b"first");
    let next = commit(remote, b"second");
    let c = parent_repo(root, &oid, URL);
    let lib = root.join("lib");
    fs::create_dir(&lib).unwrap();
    let request = || plan(&c, selection(&oid, None)).unwrap();
    assert_eq!(request().endpoint(), (URL, Access::Anonymous));
    let index = fs::read(root.join(".git/index")).unwrap();
    let config = fs::read(root.join(".git/config")).unwrap();
    assert!(matches!(
        receive(&c, request(), remote, true),
        Err(Transport(connection::Error::Cancelled))
    ));
    let stale = receive(&c, request(), remote, false).unwrap();
    fs::write(lib.join("user"), b"keep").unwrap();
    assert!(stale.publish(&c).is_err());
    assert_eq!(fs::read(lib.join("user")).unwrap(), b"keep");
    fs::remove_file(lib.join("user")).unwrap();
    let staged = receive(&c, request(), remote, false).unwrap();
    assert!(lib.read_dir().unwrap().next().is_none());
    assert!(!root.join(".git/modules").exists());
    assert_eq!(fs::read(root.join(".git/config")).unwrap(), config);
    assert_eq!(staged.publish(&c), Ok(Outcome::Completed));
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    assert_eq!(fs::read(lib.join("tracked")).unwrap(), b"first");
    assert_eq!(git(root, &["config", "submodule.vendor/lib.url"], b""), URL);
    assert_eq!(git(&lib, &["remote", "get-url", "origin"], b""), URL);
    assert!(root.join(".git/modules/vendor/lib/HEAD").is_file());
    assert!(git(root, &["submodule", "status"], b"").starts_with(&oid));
    assert_eq!(
        git(
            root,
            &["submodule", "foreach", "--quiet", "git rev-parse HEAD"],
            b""
        ),
        oid
    );
    git(
        root,
        &["submodule", "update", "--no-fetch", "--", "lib"],
        b"",
    );
    let moved = tmp.path().join("renamed parent");
    fs::rename(root, &moved).unwrap();
    let root = moved.as_path();
    let lib = root.join("lib");
    assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), oid);
    assert_eq!(git(root, &["status", "--porcelain"], b""), "");
    assert!(git(root, &["submodule", "status"], b"").starts_with(&oid));
    let c = Checkout::open(root).unwrap();
    assert!(submodule::child(&c, b"lib").unwrap().is_some());
    link(root, &next);
    let version = snapshot::read(&c, true).unwrap().version;
    assert!(matches!(
        preview(&c, &version, selection(&next, Some(oid))),
        Err(Missing)
    ));
}

#[test]
fn missing_commit_update_requires_a_safe_unchanged_address_and_exact_tip() {
    let tmp = tempfile::tempdir().unwrap();
    let server = tempfile::tempdir().unwrap();
    let (root, remote) = (tmp.path(), server.path());
    git(remote, &["init", "-qb", "main"], b"");
    let oid = commit(remote, b"remote");
    let c = parent_repo(root, &oid, URL);
    let lib = root.join("lib");
    fs::create_dir(&lib).unwrap();
    git(&lib, &["init", "-qb", "main"], b"");
    let old = commit(&lib, b"local");
    let request = || plan(&c, selection(&oid, Some(old.clone()))).unwrap();
    let stale = request();
    git(
        root,
        &[
            "config",
            "submodule.vendor/lib.url",
            "https://example.invalid/elsewhere",
        ],
        b"",
    );
    assert!(receive(&c, stale, remote, false).is_err());
    git(
        root,
        &["config", "--unset", "submodule.vendor/lib.url"],
        b"",
    );
    let missing = tempfile::tempdir().unwrap();
    git(missing.path(), &["init", "-qb", "main"], b"");
    commit(missing.path(), b"other");
    assert!(receive(&c, request(), missing.path(), false).is_err());
    assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), old);
    let update = receive(&c, request(), remote, false).unwrap();
    assert_eq!(fs::read(lib.join("tracked")).unwrap(), b"local");
    assert_eq!(update.publish(&c), Ok(Outcome::Completed));
    assert_eq!(git(&lib, &["rev-parse", "HEAD"], b""), oid);
    assert_eq!(fs::read(lib.join("tracked")).unwrap(), b"remote");
    for url in [
        "file:///tmp/local",
        "../repo",
        "ext::helper",
        "https://token@example.invalid/repo",
    ] {
        let other = tempfile::tempdir().unwrap();
        let other = parent_repo(other.path(), &oid, url);
        assert!(matches!(
            plan(&other, selection(&oid, None)),
            Err(Transport(connection::Error::Unsupported))
        ));
    }
}
