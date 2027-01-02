use super::*;
use crate::infrastructure::tests::http::Server;
use serde_json::json;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Duration;
use tokio::time::timeout;

// Drop the process-local registry at the publication boundary. Reopen
// through the public entry point so no in-memory state can help recovery.
fn interrupt(root: &Path, project: Option<&str>, publish: bool) -> (PathBuf, String) {
    let accounts = Accounts::new(Some(root.into()));
    let dir = directory(root, project).unwrap();
    let row = dir.join("s.json");
    let existing = entry(&dir, "s").unwrap().and_then(|row| row.oauth);
    let original = accounts
        .original(project, existing.as_ref().map(|_| "s"))
        .unwrap();
    let id = accounts
        .stage_from(
            project,
            tests::URL.into(),
            existing,
            tests::credentials(),
            original,
        )
        .unwrap();
    let body = json!({"transport":"http","url":tests::URL,"oauth":id}).to_string();
    let interrupted = catch_unwind(AssertUnwindSafe(|| {
        accounts.commit(&dir, "s", Some(&body), false, || {
            if publish {
                fs::write(&row, &body).unwrap();
            }
            panic!("interrupted");
        })
    }));
    assert!(interrupted.is_err());
    let file = path(&dir, &id).unwrap();
    assert!(file.is_file() && file.with_extension("pending").is_file());
    (file, body)
}

#[test]
fn either_side_of_publication_keeps_exactly_the_linked_generation() {
    for published in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let accounts = Accounts::new(Some(root.into()));
        let (old, _) = interrupt(root, None, true);
        accounts.recover(&[]);
        assert!(old.exists());
        assert!(!old.with_extension("pending").exists());
        let (new, _) = interrupt(root, None, published);
        for file in [&old, &new] {
            let marker = file.with_extension("pending");
            assert!(!fs::read_to_string(&marker).unwrap().contains("fake-token"));
            for (file, mode) in [
                (file.parent().unwrap(), 0o700),
                (file, 0o600),
                (&marker, 0o600),
            ] {
                assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, mode);
            }
        }
        accounts.recover(&[]);
        accounts.recover(&[]);
        assert_eq!(old.exists(), !published);
        assert_eq!(new.exists(), published);
        let dir = directory(root, None).unwrap();
        let linked = entry(&dir, "s").unwrap().unwrap().oauth.unwrap();
        accounts
            .access(None, "s", tests::URL, &linked, &BTreeMap::new())
            .unwrap();
        assert_eq!(fs::read_dir(dir.join(".oauth")).unwrap().count(), 1);
    }
}

#[test]
fn an_uncertain_scope_does_not_block_others_or_lose_an_unmarked_secret() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let accounts = Accounts::new(Some(root.into()));
    let (global, body) = interrupt(root, None, false);
    let (live, _) = interrupt(root, Some("live"), false);
    let (other, _) = interrupt(root, Some("other"), false);
    let dir = directory(root, None).unwrap();
    let legacy = path(&dir, &Uuid::new_v4().to_string()).unwrap();
    fs::copy(&global, &legacy).unwrap();
    for (name, data) in [
        ("bad.json", "{"),
        (".s.json.renaming", &body),
        ("s.json.tmp", &body),
    ] {
        let row = dir.join(name);
        fs::write(&row, data).unwrap();
        accounts.recover(&["live".into()]);
        assert!(global.exists() && other.exists());
        assert!(!live.exists());
        fs::remove_file(row).unwrap();
    }
    let saved = fs::read(&legacy).unwrap();
    fs::write(&legacy, b"{").unwrap();
    accounts.recover(&[]);
    assert!(global.exists() && legacy.exists());
    fs::write(&legacy, saved).unwrap();
    let alias = dir.join("alias.json");
    symlink("missing", &alias).unwrap();
    accounts.recover(&[]);
    assert!(global.exists());
    fs::remove_file(&alias).unwrap();
    fs::write(&alias, body.replace(tests::URL, "https://other.invalid")).unwrap();
    accounts.recover(&[]);
    assert!(global.exists() && !global.with_extension("pending").exists());
    fs::remove_file(alias).unwrap();
    accounts.recover(&[]);
    assert!(global.exists() && legacy.exists());
}

#[test]
fn recovery_never_follows_links_or_removes_a_replaced_or_edited_file() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let accounts = Accounts::new(Some(root.into()));
    let (file, _) = interrupt(root, None, false);
    let private = file.parent().unwrap();
    let backup = root.join("copy");
    let marker = file.with_extension("pending");
    fs::rename(&marker, &backup).unwrap();
    fs::copy(&backup, &marker).unwrap();
    accounts.recover(&[]);
    assert!(file.exists() && marker.exists());
    fs::rename(&backup, &marker).unwrap();
    fs::hard_link(&file, &backup).unwrap();
    accounts.recover(&[]);
    assert!(file.exists());
    fs::remove_file(&backup).unwrap();
    fs::set_permissions(private, fs::Permissions::from_mode(0o755)).unwrap();
    accounts.recover(&[]);
    assert!(file.exists());
    fs::set_permissions(private, fs::Permissions::from_mode(0o700)).unwrap();
    fs::rename(&file, &backup).unwrap();
    symlink(&backup, &file).unwrap();
    accounts.recover(&[]);
    assert!(file.is_symlink());
    fs::remove_file(&file).unwrap();
    fs::copy(&backup, &file).unwrap();
    accounts.recover(&[]);
    assert!(file.exists());
    fs::rename(&backup, &file).unwrap();
    let original = fs::read(&file).unwrap();
    fs::write(&file, [original.as_slice(), b" "].concat()).unwrap();
    accounts.recover(&[]);
    assert!(file.exists());
    fs::write(&file, original).unwrap();
    accounts.recover(&[]);
    assert!(!file.exists());
}

#[tokio::test]
async fn only_an_explicit_last_detach_revokes_at_the_provider() {
    let server = Server::new().await;
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let accounts = Accounts::new(Some(root.into()));
    let sign_in = |project: Option<&str>| {
        let dir = directory(root, project).unwrap();
        let credentials = serde_json::from_value(json!({
            "server":server.url, "resource":server.url,
            "metadata":{"issuer":server.issuer, "authorization_endpoint":format!("{}/auth", server.issuer),
                "token_endpoint":format!("{}/token", server.issuer), "revocation_endpoint":format!("{}/revoke", server.issuer)},
            "stored":{"issuer":server.issuer, "client_id":"test",
                "token_response":{"access_token":project.unwrap_or("global"), "token_type":"Bearer"}}
        })).unwrap();
        let id = accounts
            .stage_from(project, server.url.clone(), None, credentials, Original::New)
            .unwrap();
        let row = json!({"transport":"http","url":server.url,"oauth":id}).to_string();
        accounts
            .commit(&dir, "s", Some(&row), false, || {
                fs::write(dir.join("s.json"), &row)
            })
            .unwrap();
        let access = accounts
            .access(project, "s", &server.url, &id, &BTreeMap::new())
            .unwrap();
        (dir, access)
    };
    let (dir, access) = sign_in(Some("ws"));
    accounts.forget(&dir, || fs::remove_dir_all(&dir)).unwrap();
    assert!(!dir.exists() && access.closed().is_cancelled());
    assert!(access.token().await.is_err());
    let (dir, access) = sign_in(None);
    fs::copy(dir.join("s.json"), dir.join("alias.json")).unwrap();
    let detach = |name| {
        accounts.commit(&dir, name, None, false, || {
            fs::remove_file(dir.join(format!("{name}.json")))
        })
    };
    detach("s").unwrap();
    assert!(access.path.exists());
    detach("alias").unwrap();
    assert!(!access.path.exists());
    let request = timeout(Duration::from_secs(5), server.request())
        .await
        .unwrap();
    assert_eq!(request.route, "POST /revoke");
    let body = request.respond("200 OK", serde_json::Value::Null).await;
    assert!(String::from_utf8(body).unwrap().contains("token=global"));
    assert!(timeout(Duration::from_millis(150), server.request())
        .await
        .is_err());
}

#[test]
fn an_interruption_after_unlink_does_not_block_the_next_recovery() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let (gone, _) = interrupt(root, None, false);
    fs::remove_file(&gone).unwrap();
    let (other, _) = interrupt(root, None, false);
    Accounts::new(Some(root.into())).recover(&[]);
    assert!(!gone.with_extension("pending").exists());
    assert!(!other.exists());
}

#[test]
fn sign_out_finishes_a_published_login_when_boot_could_not_scan_the_scope() {
    for changed in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        let (file, _) = interrupt(root, None, true);
        let accounts = Accounts::new(Some(root.into()));
        let dir = directory(root, None).unwrap();
        let bad = dir.join("bad.json");
        fs::write(&bad, "{").unwrap();
        accounts.recover(&[]);
        assert!(file.with_extension("pending").exists());
        if changed {
            let id = entry(&dir, "s").unwrap().unwrap().oauth.unwrap();
            let access = accounts
                .access(None, "s", tests::URL, &id, &BTreeMap::new())
                .unwrap();
            access.refused(Some(vec!["write".into()]));
        }
        fs::remove_file(bad).unwrap();
        let row = json!({"transport":"http","url":tests::URL,"oauth":"signed-out"}).to_string();
        accounts
            .commit(&dir, "s", Some(&row), false, || {
                fs::write(dir.join("s.json"), &row)
            })
            .unwrap();
        assert!(!file.exists() && !file.with_extension("pending").exists());
    }
}

#[test]
fn empty_reservations_cannot_authorize_or_block_another_cleanup() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let accounts = Accounts::new(Some(root.into()));
    // Stop after creating a grant, after reserving a marker for an existing
    // grant, and after writing the marker but before the first secret byte.
    let (reserved, _) = interrupt(root, None, false);
    fs::remove_file(reserved.with_extension("pending")).unwrap();
    fs::write(&reserved, []).unwrap();
    let (existing, _) = interrupt(root, None, false);
    fs::write(existing.with_extension("pending"), []).unwrap();
    let (marked, _) = interrupt(root, None, false);
    fs::write(&marked, []).unwrap();
    let keep = [
        reserved,
        existing.with_extension("pending"),
        existing,
        marked.with_extension("pending"),
        marked,
    ];
    let before = keep.each_ref().map(|file| fs::read(file).unwrap());
    for _ in 0..2 {
        let (orphan, _) = interrupt(root, None, false);
        accounts.recover(&[]);
        assert!(!orphan.exists() && !orphan.with_extension("pending").exists());
        assert_eq!(keep.each_ref().map(|file| fs::read(file).unwrap()), before);
    }
}

#[test]
fn signing_out_reports_failed_cleanup_without_exposing_the_grant() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let dir = directory(root, None).unwrap();
    let (file, _) = interrupt(root, None, true);
    let accounts = Accounts::new(Some(root.into()));
    accounts.recover(&[]);
    let marker = file.with_extension("pending");
    assert!(!marker.exists());
    let id = file.file_name().unwrap().to_str().unwrap();
    let access = accounts
        .access(None, "s", tests::URL, id, &BTreeMap::new())
        .unwrap();
    let before = fs::read(&file).unwrap();
    // A dangling link occupies the marker name. create_new must refuse it,
    // while publishing the signed-out row in the parent directory succeeds.
    symlink("missing", &marker).unwrap();
    let lines = crate::infrastructure::tests::logged();
    let start = lines.lock().unwrap().len();
    let warnings = || {
        lines.lock().unwrap()[start..]
            .iter()
            .filter(|line| line.contains("account cleanup skipped"))
            .cloned()
            .collect::<Vec<_>>()
    };
    let row = json!({"transport":"http","url":tests::URL,"oauth":"signed-out"}).to_string();
    accounts
        .commit(&dir, "s", Some(&row), false, || Err(invalid()))
        .unwrap_err();
    assert!(!access.closed().is_cancelled());
    assert!(warnings().is_empty());
    let server = dir.join("s.json");
    accounts
        .commit(&dir, "s", Some(&row), false, || fs::write(&server, &row))
        .unwrap();
    assert!(access.closed().is_cancelled());
    assert_eq!(fs::read_to_string(&server).unwrap(), row);
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(marker.is_symlink());
    let messages = warnings();
    assert_eq!(messages.len(), 1);
    let message = &messages[0];
    assert!(message.starts_with("WARN"));
    for private in [id, tests::URL, "fake-token", root.to_str().unwrap()] {
        assert!(!message.contains(private));
    }
    // Deleting an already signed-out row requires no cleanup.
    accounts
        .commit(&dir, "s", None, false, || {
            fs::remove_file(dir.join("s.json"))
        })
        .unwrap();
    assert_eq!(warnings(), messages);
}
