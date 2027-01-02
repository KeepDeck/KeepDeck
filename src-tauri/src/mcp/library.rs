//! The user's library of MCP servers: the bytes on disk, and nothing else.
//!
//! `<home>/mcp/library/{global,project/<projectId>}/<name>.json` — one file per server,
//! the way the skills library keeps one directory per skill; the NAME is the
//! filename, so the two can never drift. The webview owns the schema (what a
//! server body is, what makes a name acceptable to every client); this side
//! moves bytes, refuses unsafe path segments, and keeps each file private —
//! a server's file may hold a credential, which is also why the library sits
//! under `<home>/mcp`, the directory the transport forces to 0700.
//!
//! Mechanical on purpose, and the twin of `skills/library.rs`: list, save,
//! create, delete, rename, prune — each opening with the shared path wall.
//! The commands live HERE, with the bytes they move, for the reason
//! `arming.rs` gives: the transport's module door wires the socket, the
//! bridge and the shim, and a second feature parked there is how its
//! predecessor grew.
//!
//! Every command runs under ONE lock ([`McpLibraryLock`]): a create's
//! "does it exist" and its write, a rename's collision check and its move,
//! are two steps each, and two agents' commands land on the same directory
//! at once — the webview serializes nothing across doors.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::forgotten::{Gate, Source};
use keepdeck_fs::{require_safe, write_atomic_mode};
use keepdeck_mcp_connections::{directory, oauth, Accounts, Logins, McpAccountState, McpLoginRequest, McpLoginResult};

const SERVER_FILE_EXT: &str = "json";
/// Owner-only from the first byte: the file may hold a token.
const SERVER_FILE_MODE: u32 = 0o600;
/// The library's directories, like the transport's: nobody else traverses
/// them. The parent `mcp/` is forced to 0700 by the server, but the server
/// may not have run yet when the first file is authored.
const LIBRARY_DIR_MODE: u32 = 0o700;

/// The one lock every library command takes. Tauri managed state, app-scoped
/// so tests get isolated instances; a poisoned lock (a panicked command) is
/// recovered — every operation is a single file step and leaves nothing to
/// unwind.
#[derive(Default)]
pub struct McpLibraryLock(Mutex<()>, Accounts, Logins);

impl McpLibraryLock {
    pub fn new(accounts: Accounts) -> Self {
        Self(Mutex::new(()), accounts, Logins::default())
    }

    fn hold(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// One write into a scope: under the library's lock, the commit gate asked
/// first — a closed agent writes nowhere, and a forgotten project's scope,
/// which its forgetting removes under this same lock, takes nothing more.
fn write_in(
    lock: &McpLibraryLock,
    gate: &Gate,
    root: &Path,
    writer: Option<&Source>,
    scope: &str,
    project_id: Option<&str>,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), String> {
    gate.write_under(&lock.0, writer, project_id, || {
        let dir = scope_dir(root, scope, project_id)?;
        write(&dir).map_err(|e| e.to_string())
    })
}

/// One library server on the wire (mirrors the TS `StoredMcpServer`,
/// camelCase). Content rides along — servers are small and the list IS the
/// read path, as with skills.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerDto {
    pub scope: String,
    pub project_id: Option<String>,
    pub name: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<McpAccountState>,
}

/// The directory a scope stores its servers in.
pub(super) fn scope_dir(root: &Path, scope: &str, project_id: Option<&str>) -> Result<PathBuf, String> {
    match (scope, project_id) {
        ("global", None) | ("project", Some(_)) => directory(root, project_id).map_err(|e| e.to_string()),
        _ => Err(format!("invalid scope: {scope:?} (projectId {project_id:?})")),
    }
}

fn server_file(scope_dir: &Path, name: &str) -> PathBuf {
    scope_dir.join(format!("{name}.{SERVER_FILE_EXT}"))
}

/// Every server in the library, global scope first, then projects, names
/// alphabetical — a deterministic order the UI can render as-is.
pub(super) fn list(root: &Path) -> io::Result<Vec<McpServerDto>> {
    let mut out = Vec::new();
    for (name, content) in scope_servers(&root.join("global"))? {
        out.push(McpServerDto {
            login: None,
            scope: "global".into(),
            project_id: None,
            name,
            content,
        });
    }
    for project in keepdeck_fs::sorted_dirs(&root.join("project"))? {
        let project_id = project.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (name, content) in scope_servers(&project)? {
            out.push(McpServerDto {
                login: None,
                scope: "project".into(),
                project_id: Some(project_id.clone()),
                name,
                content,
            });
        }
    }
    Ok(out)
}

/// `(name, file content)` per `<name>.json` in `dir`, names alphabetical. A
/// missing dir is just empty. Anything else in the directory is not a server
/// and is skipped; so is a file that cannot be read as text — the webview
/// judges the CONTENT, this side only judges that there is some.
///
/// A name no WRITE could accept is still listed, for the reason the skills
/// library gives: hidden, it would still be handed to the injection while
/// the app denied it existed; listed, every write refuses it loudly.
fn scope_servers(dir: &Path) -> io::Result<Vec<(String, String)>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some(SERVER_FILE_EXT) {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        out.push((name.to_string(), content));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

pub(super) fn save(scope_dir: &Path, name: &str, content: &str) -> io::Result<()> {
    require_safe(name, "server name").map_err(io::Error::other)?;
    ensure_private_dir(scope_dir)?;
    write_atomic_mode(&server_file(scope_dir, name), content.as_bytes(), Some(SERVER_FILE_MODE))
}

/// Create the scope's directory — and every missing one above it — owner-only.
/// The atomic writer would create them too, under the process umask; the
/// mode has to be set at creation, before a file lands.
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(LIBRARY_DIR_MODE);
    }
    builder.create(dir)
}

/// Write a server that must NOT already exist — the guard that holds when the
/// webview's own collision check ran against a library it could not read.
pub(super) fn create(scope_dir: &Path, name: &str, content: &str) -> io::Result<()> {
    require_safe(name, "server name").map_err(io::Error::other)?;
    if server_file(scope_dir, name).exists() {
        return Err(io::Error::other(format!(
            "a server named {name:?} already exists"
        )));
    }
    save(scope_dir, name, content)
}

/// Remove one server's file. Missing is fine.
pub(super) fn delete(scope_dir: &Path, name: &str) -> io::Result<()> {
    require_safe(name, "server name").map_err(io::Error::other)?;
    match fs::remove_file(server_file(scope_dir, name)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Rename by moving the file. Refuses to move onto an existing server —
/// unless that "existing" server IS the source under another spelling: on a
/// case-insensitive filesystem (macOS by default) `Github` → `github` finds
/// its own file at the target, and a one-step rename there is a no-op. That
/// case goes through a step-aside name, so the directory ends up holding
/// exactly the spelling asked for.
pub(super) fn rename(scope_dir: &Path, from: &str, to: &str) -> io::Result<()> {
    require_safe(from, "server name").map_err(io::Error::other)?;
    require_safe(to, "server name").map_err(io::Error::other)?;
    let source = server_file(scope_dir, from);
    let target = server_file(scope_dir, to);
    if from == to {
        return if source.exists() {
            Ok(())
        } else {
            Err(io::Error::new(ErrorKind::NotFound, format!("no server named {from:?}")))
        };
    }
    if target.exists() {
        if !same_file(&source, &target)? {
            return Err(io::Error::other(format!("a server named {to:?} already exists")));
        }
        let aside = scope_dir.join(format!(".{from}.{SERVER_FILE_EXT}.renaming"));
        fs::rename(&source, &aside)?;
        return fs::rename(&aside, &target).inspect_err(|_| {
            // Put it back under its old name rather than leave it hidden.
            let _ = fs::rename(&aside, &source);
        });
    }
    fs::rename(source, target)
}

/// Whether two paths name one inode — the only way to tell a case-only
/// rename from a collision without knowing the filesystem's rules.
fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (ma, mb) = (fs::metadata(a)?, fs::metadata(b)?);
        Ok(ma.dev() == mb.dev() && ma.ino() == mb.ino())
    }
    #[cfg(not(unix))]
    {
        Ok(fs::canonicalize(a)? == fs::canonicalize(b)?)
    }
}

/// Forget a project's whole library scope. Project ids are REUSED slots,
/// so a scope left behind would be inherited — servers, tokens and all — by
/// the next project to take the id. Missing is fine.
pub(super) fn forget_project(root: &Path, project_id: &str) -> io::Result<()> {
    require_safe(project_id, "project id").map_err(io::Error::other)?;
    match fs::remove_dir_all(root.join("project").join(project_id)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Drop the scopes of projects that no longer exist — the crash path,
/// where the deck never got to call [`forget_project`] and the next
/// project to take a freed id would inherit the scope. One stubborn
/// directory does not keep the rest, and is said.
pub(super) fn prune(root: &Path, live: &[String]) -> io::Result<()> {
    let dead = keepdeck_fs::sorted_dirs(&root.join("project"))?
        .into_iter()
        .filter(|dir| !live.iter().any(|id| dir.file_name().is_some_and(|name| name == id.as_str())));
    keepdeck_fs::remove_each(dead, |dir| fs::remove_dir_all(dir))
}

/// One closed project's scope goes, under the library's lock.
pub(crate) fn forget_scope(lock: &McpLibraryLock, project_id: &str) -> Result<(), String> {
    let _held = lock.hold();
    let root = library_root()?;
    let dir = scope_dir(&root, "project", Some(project_id))?;
    lock.2.forget(project_id);
    lock.1.forget(&dir, || forget_project(&root, project_id)).map_err(|e| e.to_string())
}

/// Keep only the `live` projects' scopes, under the library's lock.
pub(crate) fn retain_scopes(lock: &McpLibraryLock, live: &[String]) -> Result<(), String> {
    let _held = lock.hold();
    let pruned = prune(&library_root()?, live);
    lock.1.recover(live);
    pruned.map_err(|e| e.to_string())
}

fn library_root() -> Result<PathBuf, String> {
    crate::paths::mcp_library().ok_or_else(|| "no home directory for the MCP library".to_string())
}

// Only the editor invokes these commands. No browser intent is registered
// on the agent MCP command surface.
#[tauri::command]
pub async fn mcp_login<R: tauri::Runtime>(
    app: tauri::AppHandle<R>, lock: tauri::State<'_, McpLibraryLock>, request: McpLoginRequest,
) -> Result<McpLoginResult, ()> {
    use tauri_plugin_opener::OpenerExt;
    Ok(lock.2.run(&lock.1, request, move |url| {
        app.opener().open_url(url, None::<&str>).map_err(|_| oauth::Error::Browser)
    }).await)
}

#[tauri::command]
pub fn mcp_login_cancel(lock: tauri::State<'_, McpLibraryLock>, attempt: String) {
    lock.2.cancel(&attempt);
}

#[tauri::command(async)]
pub fn mcp_login_discard(lock: tauri::State<'_, McpLibraryLock>, id: String) {
    lock.1.discard(&id);
}

#[tauri::command(async)]
pub fn mcp_login_status(lock: tauri::State<'_, McpLibraryLock>, project: Option<String>,
    url: String, id: String) -> McpLoginResult {
    lock.1.status(project.as_deref(), &url, &id)
}

/// Every server in the library, in the order [`list`] gives.
#[tauri::command(async)]
pub fn mcp_library_list(lock: tauri::State<'_, McpLibraryLock>) -> Result<Vec<McpServerDto>, String> {
    let _held = lock.hold();
    let mut rows = list(&library_root()?).map_err(|e| e.to_string())?;
    for row in &mut rows {
        row.login = lock.1.summary(row.project_id.as_deref(), &row.content);
    }
    Ok(rows)
}

/// Full saves use the original string wire format. A partial edit must still
/// be based on the file the library read when it composed the replacement.
#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ServerWrite {
    Full(String),
    Checked { expected: String, replacement: String },
}

impl ServerWrite {
    fn resolve(self, dir: &Path, name: &str) -> io::Result<String> {
        match self {
            Self::Full(content) => Ok(content),
            Self::Checked { expected, replacement } => {
                require_safe(name, "server name").map_err(io::Error::other)?;
                let path = server_file(dir, name);
                if !fs::symlink_metadata(&path)?.is_file() || fs::read(&path)? != expected.as_bytes() {
                    return Err(io::Error::from(ErrorKind::InvalidData));
                }
                Ok(replacement)
            }
        }
    }
}

/// Write one server's file (content is composed and validated by the webview;
/// this side refuses unsafe path segments — and, when the caller says this is
/// a CREATE, a name that is already taken).
/// `writer`: the agent writing, as the app knows it; none for the person.
/// The library's lock and the commit gate are the app's managed state.
#[tauri::command(async)]
pub fn mcp_library_save<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    writer: Option<Source>,
    scope: String,
    project_id: Option<String>,
    name: String,
    content: ServerWrite,
    expect_new: bool,
) -> Result<(), String> {
    use tauri::Manager;
    let (lock, gate) = (app.state::<McpLibraryLock>(), app.state::<Gate>());
    write_in(&lock, &gate, &library_root()?, writer.as_ref(), &scope, project_id.as_deref(), |dir| {
        let content = content.resolve(dir, &name)?;
        lock.1.commit(dir, &name, Some(&content), writer.is_some(), || {
            if expect_new {
                create(dir, &name, &content)
            } else {
                save(dir, &name, &content)
            }
        })
    })
}

/// Remove one server. Missing is fine.
#[tauri::command(async)]
pub fn mcp_library_delete(
    lock: tauri::State<'_, McpLibraryLock>,
    gate: tauri::State<'_, Gate>,
    writer: Option<Source>,
    scope: String,
    project_id: Option<String>,
    name: String,
) -> Result<(), String> {
    write_in(&lock, &gate, &library_root()?, writer.as_ref(), &scope, project_id.as_deref(), |dir| {
        lock.1.commit(dir, &name, None, writer.is_some(), || delete(dir, &name))
    })
}

/// Rename one server. Refuses to move onto an existing one.
#[tauri::command(async)]
pub fn mcp_library_rename(
    lock: tauri::State<'_, McpLibraryLock>,
    gate: tauri::State<'_, Gate>,
    writer: Option<Source>,
    scope: String,
    project_id: Option<String>,
    from: String,
    to: String,
) -> Result<(), String> {
    write_in(&lock, &gate, &library_root()?, writer.as_ref(), &scope, project_id.as_deref(), |dir| {
        lock.1.rename(dir, &from, &to, || rename(dir, &from, &to))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        (dir, root)
    }

    fn global(root: &Path) -> PathBuf {
        root.join("global")
    }

    fn project(root: &Path, id: &str) -> PathBuf {
        root.join("project").join(id)
    }

    #[test]
    fn a_forgotten_writer_or_scope_writes_nothing_into_the_library() {
        let (_tmp, root) = root();
        let lock = McpLibraryLock::default();
        let forget = crate::forgotten::testing::Forget::default();
        let gate = forget.gate();
        forget.forget("ws-gone");
        forget.forget("pane-7");
        let closed = Source { project: "ws-1".into(), team: None, pane: Some("pane-7".into()) };
        let into = |writer: Option<&Source>, project_id: &str| {
            write_in(&lock, &gate, &root, writer, "project", Some(project_id), |dir| save(dir, "git", "{}"))
        };
        assert!(into(None, "ws-gone").unwrap_err().contains("closed"));
        assert!(into(Some(&closed), "ws-1").is_err());
        assert!(!project(&root, "ws-gone").exists() && !project(&root, "ws-1").exists(), "nothing written");
        into(None, "ws-1").expect("the person writes into a live project");
        assert!(project(&root, "ws-1").join("git.json").is_file());
    }

    #[test]
    fn save_list_roundtrip_orders_global_before_projects() {
        let (_tmp, root) = root();
        save(&project(&root, "ws-2"), "github", "{project two}").unwrap();
        save(&global(&root), "github", "{global github}").unwrap();
        save(&global(&root), "fs", "{global fs}").unwrap();

        let all = list(&root).unwrap();
        let brief: Vec<(&str, Option<&str>, &str)> = all
            .iter()
            .map(|s| (s.scope.as_str(), s.project_id.as_deref(), s.name.as_str()))
            .collect();
        assert_eq!(
            brief,
            vec![
                ("global", None, "fs"),
                ("global", None, "github"),
                ("project", Some("ws-2"), "github"),
            ]
        );
        assert_eq!(all[1].content, "{global github}");

        // The wire shape the webview reads — pin the camelCase field.
        let json = serde_json::to_value(&all[2]).unwrap();
        assert_eq!(json["projectId"], "ws-2");
        assert_eq!(json["scope"], "project");
    }

    #[test]
    fn a_missing_library_lists_empty() {
        let (_tmp, root) = root();
        assert_eq!(list(&root).unwrap(), Vec::<McpServerDto>::new());
    }

    #[test]
    fn only_server_files_are_servers() {
        // A stray note, a directory, an editor backup — none of them is a
        // server, and none may reach the injection as one.
        let (_tmp, root) = root();
        save(&global(&root), "github", "{}").unwrap();
        fs::write(global(&root).join("README.md"), "notes").unwrap();
        fs::write(global(&root).join("github.json.bak"), "{}").unwrap();
        fs::create_dir_all(global(&root).join("nested.json")).unwrap();

        let names: Vec<String> = list(&root).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["github".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn a_server_file_is_private_to_its_owner() {
        // The file may hold a token. Owner-only, and from the first byte —
        // the mode is set on the temp file before the content lands.
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, root) = root();
        save(&global(&root), "github", "{\"token\":\"x\"}").unwrap();
        let mode = fs::metadata(global(&root).join("github.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn the_library_directories_are_private_to_their_owner() {
        // Created by the first save, before the transport ever forced the
        // parent to 0700 — so the library sets its own walls.
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, root) = root();
        save(&project(&root, "ws-1"), "github", "{}").unwrap();
        for dir in [root.clone(), root.join("project"), project(&root, "ws-1")] {
            let mode = fs::metadata(&dir).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", dir.display());
        }
    }

    #[test]
    fn unsafe_names_are_refused() {
        let (_tmp, root) = root();
        for bad in ["", "../evil", "a/b", ".hidden", "-lead", &"x".repeat(65)] {
            assert!(save(&global(&root), bad, "{}").is_err(), "accepted {bad:?}");
        }
        assert!(scope_dir(&root, "project", Some("../up")).is_err());
        assert!(scope_dir(&root, "project", None).is_err());
        assert!(scope_dir(&root, "other", None).is_err());
    }

    #[test]
    fn a_partial_update_cannot_revert_an_intervening_edit_or_recreate_a_deleted_server() {
        let (_temp, dir) = root();
        let change = || serde_json::from_str::<ServerWrite>(
            r#"{"expected":"original","replacement":"shared"}"#,
        ).unwrap();
        let full = serde_json::from_str::<ServerWrite>(r#""original""#).unwrap();
        save(&dir, "server", &full.resolve(&dir, "server").unwrap()).unwrap();
        assert_eq!(change().resolve(&dir, "server").unwrap(), "shared");
        save(&dir, "server", "rotated").unwrap();
        assert!(change().resolve(&dir, "server").is_err());
        assert_eq!(fs::read_to_string(server_file(&dir, "server")).unwrap(), "rotated");
        delete(&dir, "server").unwrap();
        assert!(change().resolve(&dir, "server").is_err());
    }

    #[test]
    fn create_refuses_a_taken_name_and_save_overwrites() {
        let (_tmp, root) = root();
        create(&global(&root), "github", "{v1}").unwrap();
        assert!(create(&global(&root), "github", "{v2}").is_err());
        assert_eq!(list(&root).unwrap()[0].content, "{v1}");

        save(&global(&root), "github", "{v2}").unwrap();
        assert_eq!(list(&root).unwrap()[0].content, "{v2}");
    }

    #[test]
    fn delete_removes_and_tolerates_absence() {
        let (_tmp, root) = root();
        save(&global(&root), "github", "{}").unwrap();
        delete(&global(&root), "github").unwrap();
        assert!(list(&root).unwrap().is_empty());
        delete(&global(&root), "github").unwrap();
        assert!(delete(&global(&root), "../up").is_err());
    }

    #[test]
    fn forgetting_a_project_takes_its_scope_and_nothing_else() {
        // Ids are reused slots: a scope left behind would hand the next
        // project with this id the old one's servers and tokens.
        let (_tmp, root) = root();
        save(&project(&root, "ws-1"), "github", "{token}").unwrap();
        save(&project(&root, "ws-2"), "fs", "{}").unwrap();
        save(&global(&root), "shared", "{}").unwrap();

        forget_project(&root, "ws-1").unwrap();
        let all = list(&root).unwrap();
        let brief: Vec<(&str, &str)> =
            all.iter().map(|s| (s.scope.as_str(), s.name.as_str())).collect();
        assert_eq!(brief, vec![("global", "shared"), ("project", "fs")]);
        assert!(!project(&root, "ws-1").exists());

        forget_project(&root, "ws-1").unwrap(); // absence is fine
        assert!(forget_project(&root, "../global").is_err());
        assert!(global(&root).join("shared.json").exists());
    }

    #[test]
    fn rename_moves_the_file_and_refuses_collisions() {
        let (_tmp, root) = root();
        save(&global(&root), "github", "{gh}").unwrap();
        save(&global(&root), "fs", "{fs}").unwrap();

        rename(&global(&root), "github", "github-remote").unwrap();
        let names: Vec<String> = list(&root).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["fs".to_string(), "github-remote".to_string()]);

        // Onto an existing server — refused, both survive untouched.
        assert!(rename(&global(&root), "github-remote", "fs").is_err());
        assert_eq!(list(&root).unwrap()[0].content, "{fs}");
        assert_eq!(list(&root).unwrap()[1].content, "{gh}");
        assert!(rename(&global(&root), "github-remote", "../up").is_err());
        assert!(rename(&global(&root), "missing", "x").is_err());
    }

    #[test]
    fn a_case_only_rename_lands_the_spelling_asked_for() {
        // On a case-insensitive filesystem the target "exists" — it is the
        // source — and a one-step rename is a no-op; on a case-sensitive one
        // it is an ordinary move. Either way the directory ends up holding
        // exactly `github`, and nothing stepped aside is left behind.
        let (_tmp, root) = root();
        save(&global(&root), "Github", "{gh}").unwrap();

        rename(&global(&root), "Github", "github").unwrap();
        let entries: Vec<String> = fs::read_dir(global(&root))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["github.json".to_string()]);
        assert_eq!(list(&root).unwrap()[0].content, "{gh}");

        // Renaming onto itself is a no-op that still requires the source.
        rename(&global(&root), "github", "github").unwrap();
        assert!(rename(&global(&root), "nope", "nope").is_err());
    }

    #[test]
    fn pruning_drops_the_scopes_of_projects_that_are_gone() {
        // The crash path: the deck never got to forget the project, and its
        // id will be handed to the next one.
        let (_tmp, root) = root();
        save(&project(&root, "ws-1"), "github", "{token}").unwrap();
        save(&project(&root, "ws-2"), "fs", "{}").unwrap();
        save(&global(&root), "shared", "{}").unwrap();

        prune(&root, &["ws-2".to_string()]).unwrap();
        let brief: Vec<(String, String)> = list(&root)
            .unwrap()
            .into_iter()
            .map(|s| (s.scope, s.name))
            .collect();
        assert_eq!(
            brief,
            vec![("global".to_string(), "shared".to_string()), ("project".to_string(), "fs".to_string())]
        );
        // No projects at all is a pass over nothing, not an error.
        prune(&root.join("elsewhere"), &[]).unwrap();
    }
}
