//! Exercise writes to the real object database under the same mask as a
//! control repository. Never change the test runner's process-wide umask.
use super::{Action, Base, Edit, Inputs};
use crate::{checkout::Checkout, index, support::git};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

#[test]
fn frozen_writers_keep_fsync_components_and_the_stash_flush() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-qb", "main"], b"");
    git(repo, &["config", "core.fsync", "index"], b"");
    git(repo, &["config", "--add", "core.fsync", "loose-object,reference"], b"");
    git(repo, &["config", "core.fsyncMethod", "fsync"], b"");
    fs::write(repo.join("file"), b"stage").unwrap();
    let checkout = Checkout::open(repo).unwrap();
    index::prepare(&checkout, Action::Stage, &[b"file".to_vec()])
        .unwrap()
        .apply(&checkout)
        .unwrap();
    let base = Base::read(&checkout).unwrap();
    let mut inputs = Inputs::index_only(&base.layout).unwrap();
    let edit = Edit::new(&base, &mut inputs, true).unwrap();
    let keys = ["config", "--get-all", "core.fsync"];
    assert_eq!(edit.git(&keys, &[], 256).unwrap(), b"index\nloose-object,reference\n");
    let method = ["config", "--get", "core.fsyncMethod"];
    assert_eq!(edit.git(&method, &[], 256).unwrap(), b"fsync\n");
    edit.tree().unwrap();
    edit.store_working(b"file", b"working").unwrap();
    drop(edit);

    git(repo, &["config", "core.fsyncMethod", "writeout-only"], b"");
    let config = super::Frozen::for_update(&base.layout).unwrap();
    let edit = Edit::with_config(&base, &mut inputs, true, config.into()).unwrap();
    assert_eq!(edit.git(&keys, &[], 256).unwrap(), b"index\nloose-object,reference\n");
    assert_eq!(edit.git(&method, &[], 256).unwrap(), b"writeout-only\n");
    let edit = edit.durable();
    assert_eq!(edit.git(&method, &[], 256).unwrap(), b"fsync\n");
    assert_eq!(edit.git(&["config", "--get", "core.fsync"], &[], 256).unwrap(), b"all\n");
}

fn modes(root: &Path, oid: &str) -> (u32, u32) {
    let dir = root.join(".git/objects").join(&oid[..2]);
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o7777;
    (mode(&dir.join(&oid[2..])), mode(&dir))
}

#[test]
fn shared_objects_match_git_for_stage_tree_and_working_blob() {
    const CHILD: &str = "KEEPDECK_SHARED_MODE_TEST";
    let Ok(sharing) = std::env::var(CHILD) else {
        for (sharing, mask) in [("group", "077"), ("0640", "022")] {
            let home = tempfile::tempdir().unwrap();
            let result = Command::new("/bin/sh")
                .args(["-ec", r#"umask "$1"; shift; exec "$@""#, "mask", mask])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", "index::edit::policy::shared_objects_match_git_for_stage_tree_and_working_blob"])
                .env_clear()
                .env("HOME", home.path())
                .env("TMPDIR", home.path())
                .env("PATH", keepdeck_env::augmented_path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env(CHILD, sharing)
                .output()
                .unwrap();
            assert!(
                result.status.success() && home.path().join("checked").is_file(),
                "{sharing} {mask} {}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
        return;
    };
    let control = tempfile::tempdir().unwrap();
    let local = tempfile::tempdir().unwrap();
    let repo = local.path();
    let other = control.path();
    for dir in [repo, other] {
        git(dir, &["init", "-qb", "main"], b"");
        git(dir, &["config", "core.sharedRepository", &sharing], b"");
        fs::write(dir.join("file"), b"stage").unwrap();
    }
    git(other, &["update-index", "--add", "file"], b"");
    let staged = git(other, &["rev-parse", ":file"], b"");
    let tree = git(other, &["write-tree"], b"");
    let working = git(other, &["hash-object", "-w", "--path=file", "--stdin"], b"working");

    let checkout = Checkout::open(repo).unwrap();
    let plan = index::prepare(&checkout, Action::Stage, &[b"file".to_vec()]).unwrap();
    plan.apply(&checkout).unwrap();
    let base = Base::read(&checkout).unwrap();
    let mut inputs = Inputs::index_only(&base.layout).unwrap();
    let edit = Edit::new(&base, &mut inputs, true).unwrap();
    assert_eq!(edit.tree().unwrap(), tree);
    assert_eq!(edit.store_working(b"file", b"working").unwrap(), working);
    for oid in [staged, tree, working] {
        assert_eq!(modes(repo, &oid), modes(other, &oid), "{sharing} {oid}");
    }
    fs::File::create_new(Path::new(&std::env::var_os("HOME").unwrap()).join("checked")).unwrap();
}
