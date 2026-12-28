//! Arming a pane's working directory with what an agent's plugin declares
//! (`AgentHooks["arm.plan"]`, plugin API 72): a file, or a symlink, at a path
//! relative to the cwd — for a CLI whose only door for something is a place
//! in the directory it starts in.
//!
//! The PLUGIN says what is planted; this engine owns everything that makes
//! planting in a user's directory safe, the same for every agent. The
//! guarantee: whatever happens, a crash at any point included, nothing of the
//! user's is written over, moved or removed.
//!
//! - What is ours is read from the disk, every time ([`proof`]): a link by
//!   where it points — into the plugin's own directories of its workspace —
//!   and a file by being exactly the file KeepDeck landed, entry and bytes.
//!   A record ([`registry`]) only says where to look. Anything not provably
//!   ours is left as it is, and said: a file an older build recorded without
//!   a receipt too.
//! - Nothing is planted or taken back through a folder on the way that is a
//!   file or a link ([`disk`]): every change goes through the open folder it
//!   happens in, and only into an empty name, or over what is provably ours.
//!   The one link on the way that gives way is the one older builds made to
//!   codex's whole skills folder.
//! - Every planting is recorded before it is made, a file as prepared until
//!   it is seen in place, and every temporary's name before it is made, so a
//!   crash leaves a record that settles from what stands, never a planting or
//!   a temporary no record names. A record that cannot be read now is kept,
//!   never let go on an error.
//! - Git is kept blind to exactly what is planted — its temporaries too —
//!   never to the user's files beside it ([`lines`]), from before it is
//!   published. If the lines or the record will not go in first, nothing
//!   that stands is changed.
//! - A path still declared keeps what stood there until its new planting
//!   takes its place; only what is no longer declared is taken back.
//! - While any workspace's record will not read, nothing that stands is
//!   changed or taken back: that record could be the claim on it.
//! - One path in one directory belongs to one plugin; a path is the entry it
//!   names, not its spelling ([`registry::slot`]). Two workspaces sharing a directory plant there
//!   side by side, so an agent started in it sees both sets.
//!
//! Not covered, by design: someone editing the very entry, or a folder on
//! its way, during the moment of a pass; and two KeepDeck homes changing one
//! repo's exclude file at the same time. Known limits, accepted: after a
//! crash, an empty folder made on the way may stay behind unnamed, and a link
//! of ours planted the instant before it stays unrecorded — hidden by the
//! line its intent owes, adopted by the next pass that still declares it.
//!
//! Each `arm` call speaks for ONE plugin in ONE directory, and for its whole
//! set there: what it no longer declares is taken back. The host orders every
//! call against worktree teardown; the lock here only keeps two calls from
//! interleaving.

mod disk;
mod lifecycle;
mod lines;
mod proof;
mod registry;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use crate::lifecycle::Lifecycle;
use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::ids::{CommandId, PermitId, WorkspaceId};
use keepdeck_lifecycle::domain::machine::Event;
use keepdeck_lifecycle::domain::model::Answer;
use keepdeck_lifecycle::infrastructure::requester::Requester;
use serde::{Deserialize, Serialize};

use registry::{canonical, Held, Ledger, Place, What};

/// One pass at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// How much one arming may plant, in UTF-8 bytes — the contract's `ARM_CAPS`
/// (plugin API 73; 256 entries since 84, room for a link per shared skill),
/// read from `armCaps.json`, the one file the plugin API reads it from too.
/// The first `entries_max` entries are planted and each one past them is
/// refused; a set past the content total is refused whole; one entry past its
/// own cap alone.
#[derive(Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE", deny_unknown_fields)]
struct ArmCaps {
    entries_max: usize,
    path_max_bytes: usize,
    target_max_bytes: usize,
    content_max_bytes: usize,
    total_content_max_bytes: usize,
}

static CAPS: LazyLock<ArmCaps> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../packages/plugin-api/src/context/armCaps.json"))
        .expect("the plugin API's armCaps.json reads as the arm caps")
});

/// One thing a plugin wants in the pane's cwd (mirrors the TS `CwdArm`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CwdArm {
    File { path: String, content: String },
    Symlink { path: String, target: String },
}

impl CwdArm {
    fn path(&self) -> &str {
        match self {
            CwdArm::File { path, .. } | CwdArm::Symlink { path, .. } => path,
        }
    }
}

/// A path we did not plant, and why — in words the app puts on screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmRefusal {
    pub path: String,
    pub reason: String,
}

/// One arming pass (mirrors the TS wire, camelCase).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CwdArmReport {
    pub armed: Vec<String>,
    pub refused: Vec<ArmRefusal>,
}

/// One plugin's complete set for one directory, as sent by the page.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CwdArmRequest {
    plugin_id: String,
    workspace_id: String,
    cwd: String,
    arms: Vec<CwdArm>,
    skills_dir: Option<String>,
}

/// A link may point into the plugin's own workspace directory or the plan's
/// `skills_dir`. The lifecycle grants admission separately for each command.
#[tauri::command]
pub async fn cwd_arm(
    lifecycle: tauri::State<'_, Lifecycle>,
    permit: PermitId,
    command: CommandId,
    request: CwdArmRequest,
) -> Result<CwdArmReport, String> {
    let CwdArmRequest { plugin_id, workspace_id: ws_id, cwd, arms, skills_dir } = request;
    if !crate::plugin_workspaces::is_plugin_id(&plugin_id) {
        return Err(format!("unsafe plugin id: {plugin_id:?}"));
    }
    if !keepdeck_fs::is_safe_segment(&ws_id) {
        return Err(format!("unsafe workspace id: {ws_id:?}"));
    }
    let home = home()?;
    let machine = lifecycle.requester();
    let dir = Dir::new(&cwd);
    let workspace = WorkspaceId(ws_id.clone());
    // The blocking task owns admission through completion, even if the
    // window vanishes. Check after any wait for another writer or disarm.
    tokio::task::spawn_blocking(move || {
        let _guard = lock();
        let reply = tokio::runtime::Handle::current().block_on(machine.request(|ask| Event::BeginArm { ask, permit, command, workspace, dir: dir.clone() }));
        if !matches!(reply, Response::Replied(Answer::Leased { permit: held }) if held == permit) {
            return Err("planting permit refused".to_owned());
        }
        let _writing = Writing { machine, permit };
        Ok(arm_locked(&home, &plugin_id, &ws_id, dir.as_str(), &arms, skills_dir.map(PathBuf::from)))
    }).await.map_err(|error| error.to_string())?
}

struct Writing {
    machine: Requester,
    permit: PermitId,
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.machine.send(Event::ArmEnded { permit: self.permit });
    }
}

#[cfg(test)]
pub(crate) fn arm_in(home: &Path, plugin_id: &str, ws_id: &str, cwd: &str, arms: &[CwdArm], skills_dir: Option<PathBuf>) -> CwdArmReport {
    let _guard = lock();
    arm_locked(home, plugin_id, ws_id, cwd, arms, skills_dir)
}

/// One arming pass, against the records of `home`.
fn arm_locked(
    home: &Path,
    plugin_id: &str,
    ws_id: &str,
    cwd: &str,
    arms: &[CwdArm],
    skills_dir: Option<PathBuf>,
) -> CwdArmReport {
    let mut allowed = vec![crate::plugin_workspaces::path_in(home, plugin_id, ws_id)];
    allowed.extend(skills_dir);
    let (report, stats) = lifecycle::arm(&records_root(home), home, plugin_id, ws_id, cwd, arms, &allowed);
    log::debug!("cwd arming: {plugin_id} in {cwd} for {ws_id}: {} armed, {} refused, {stats:?}", report.armed.len(), report.refused.len());
    report
}

/// Keep only the `live` workspaces' plantings — boot's reconciliation.
pub(crate) fn retain(live: &[String]) -> Result<(), String> {
    let home = home()?;
    let _guard = lock();
    prune(&records_root(&home), &home, live).map_err(|e| e.to_string())
}

/// One closed workspace's plantings go, wherever they are.
pub(crate) fn forget(ws_id: &str) -> Result<(), String> {
    let home = home()?;
    let _guard = lock();
    drop_workspaces(&records_root(&home), &home, |ws| ws == ws_id).map_err(|e| e.to_string())
}

/// Everything planted in one folder goes — a folder a close takes back.
pub(crate) fn disarm_dir(dir: &str) -> Result<(), String> {
    let home = home()?;
    let _guard = lock();
    disarm(&records_root(&home), &home, dir).map_err(|e| e.to_string())
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// KeepDeck's home, real path: links are judged against directories in it.
fn home() -> Result<PathBuf, String> {
    let home = crate::paths::keepdeck_home().ok_or("no home directory for cwd arming")?;
    Ok(std::fs::canonicalize(&home).unwrap_or(home))
}

/// Where the per-workspace records live under KeepDeck's home.
pub(crate) fn records_root(home: &Path) -> PathBuf {
    home.join("cwd-arms")
}

/// Take back the link builds before API 73 made in `cwd` for codex's whole
/// skills folder — by the same proof, and through the same open folders, as
/// the engine gives way to it — unless the engine records that place: then it
/// is the engine's to settle. The folder it sat in stays: nothing proves it
/// was theirs. An unreadable record is an error: it may claim that place.
pub(crate) fn retire_historical_link(home: &Path, cwd: &Path) -> io::Result<()> {
    let _guard = lock();
    let home = std::fs::canonicalize(home)?;
    let ledger = Ledger::read(&records_root(&home))?;
    whole(&ledger)?;
    lifecycle::retire_historical_link(&home, &ledger, &cwd.to_string_lossy())
}

/// Take back everything `plugin` planted, in every folder of every workspace
/// — for one that plants nothing any more, so no pass of its own ever will.
/// An error names what stays recorded, for the next call to try again.
pub(crate) fn retire_plugin(home: &Path, plugin: &str) -> io::Result<()> {
    let _guard = lock();
    let home = std::fs::canonicalize(home)?;
    take_back(&records_root(&home), &home, |place| place.plugin == plugin)
}

/// An error naming the record that will not read, when one will not.
fn whole(ledger: &Ledger) -> io::Result<()> {
    match ledger.unreadable.first() {
        Some(ws) => Err(io::Error::other(format!("the record of {ws} is unreadable — nothing was taken back"))),
        None => Ok(()),
    }
}

/// Take back what was planted in the folder `dir`, however it is spelled —
/// or an error naming what could not be taken back, which stays recorded so
/// the next disarm or prune tries it again. Whether the folder is free to
/// take back is the lifecycle's to know: it plans this only for a folder no
/// team sits in.
fn disarm(root: &Path, home: &Path, dir: &str) -> io::Result<()> {
    let gone = canonical(dir);
    take_back(root, home, |place| place.cwd == gone)
}

/// Take back every place `gone` picks, whichever workspace recorded it.
fn take_back(root: &Path, home: &Path, gone: impl Fn(&Place) -> bool) -> io::Result<()> {
    let mut ledger = Ledger::read(root)?;
    whole(&ledger)?;
    let failed = sweep(&mut ledger, home, |_, place| gone(place))?;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!("could not take back {}", plantings(&failed))))
    }
}

/// Dead workspaces' plantings go: every workspace not `live`.
fn prune(root: &Path, home: &Path, live: &[String]) -> io::Result<()> {
    drop_workspaces(root, home, |ws| !live.iter().any(|id| id == ws))
}

/// The plantings of every workspace that is `gone` go. A gone workspace's
/// unreadable record is set aside (its plantings stay where they are,
/// unclaimed); while a kept one's will not read, nothing goes, and a
/// planting that would not go stays recorded: either is an error, so the
/// sweep is asked again. A folder made for a planting that another
/// workspace's still sits in is no failure — its record stays, and it goes
/// with the last of them.
fn drop_workspaces(root: &Path, home: &Path, gone: impl Fn(&str) -> bool) -> io::Result<()> {
    let mut ledger = Ledger::read(root)?;
    let mut unreadable = Vec::new();
    for ws in std::mem::take(&mut ledger.unreadable) {
        if !gone(&ws) {
            unreadable.push(ws);
        } else if let Err(e) = ledger.set_aside(&ws) {
            log::warn!("cwd arming: setting the unreadable record of {ws} aside failed: {e}");
            unreadable.push(ws);
        }
    }
    if let Some(ws) = unreadable.first() {
        return Err(io::Error::other(format!("the record of {ws} is unreadable — nothing swept")));
    }
    let mut failed = sweep(&mut ledger, home, |ws, _| gone(ws))?;
    failed.retain(|place| !matches!(place.what, What::Dir { .. }));
    if failed.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!("sweeping left {}", plantings(&failed))))
    }
}

/// Retire every place `gone` picks, across workspaces, through the one
/// lifecycle: plantings and reserved names first, then the folders made for
/// them, then the lines nothing needs any more. Before any link is taken
/// back, each record of one says only the line it owes, so a crash between
/// the two leaves no record claiming the slot; if that record will not go,
/// nothing is taken back. Each workspace's record then keeps what would not
/// go, and every line still owed; only a planting that would not go is a
/// failure.
fn sweep(ledger: &mut Ledger, home: &Path, gone: impl Fn(&str, &Place) -> bool) -> io::Result<Vec<Place>> {
    let mut leaving: Vec<Held> = Vec::new();
    let mut staying: Vec<Held> = Vec::new();
    for (ws, place) in ledger.all() {
        let entry = (ws.to_string(), place.clone());
        if gone(ws, place) {
            leaving.push(entry);
        } else {
            staying.push(entry);
        }
    }
    if leaving.is_empty() {
        return Ok(Vec::new());
    }
    let mut lines = lines::Lines::default();
    // Every record of a leaving link is lowered with it — another folder's
    // record of the very same link too, whichever workspace holds it.
    let links: BTreeSet<String> =
        leaving.iter().filter(|(_, p)| matches!(p.what, What::Symlink { .. })).filter_map(|(_, p)| p.leaf()).collect();
    let names_a_leaving_link =
        |p: &Place| matches!(p.what, What::Symlink { .. }) && p.leaf().is_some_and(|own| links.contains(&own));
    let mut lower = |held: &Held| match &held.1.what {
        What::Symlink { .. } if names_a_leaving_link(&held.1) => {
            lines.line_left(held.1.clone()).map(|line| (held.0.clone(), line))
        }
        _ => Some(held.clone()),
    };
    let lowered: Vec<Held> = leaving.iter().filter_map(&mut lower).collect();
    // One to one with `staying`: None where a lowered record owes no line.
    let lowered_staying: Vec<Option<Held>> = staying.iter().map(&mut lower).collect();
    if let Err(e) = record(ledger, lowered_staying.iter().flatten().chain(&lowered)) {
        // Records already lowered go back as they were: their links still
        // stand, and nothing else would ever take them back.
        if let Err(back) = record(ledger, staying.iter().chain(&leaving)) {
            log::warn!("cwd arming: restoring records after a failed write failed: {back}");
        }
        return Err(e);
    }
    let (dirs, plantings): (Vec<Held>, Vec<Held>) =
        leaving.into_iter().partition(|(_, p)| matches!(p.what, What::Dir { .. }));
    let lifecycle::Outcome { mut released, mut retained } = lifecycle::retire(home, true, plantings);
    // A staying record of a link that would not go is restored; of one that
    // went, it keeps only its line.
    let stuck: BTreeSet<String> = retained.iter().filter_map(|(_, p)| p.leaf()).collect();
    let staying: Vec<Held> = staying
        .into_iter()
        .zip(lowered_staying)
        .filter_map(|(original, lowered)| {
            let stays = !names_a_leaving_link(&original.1) || original.1.leaf().is_some_and(|own| stuck.contains(&own));
            if stays { Some(original) } else { lowered }
        })
        .collect();
    let holding: Vec<&Place> = staying.iter().chain(&retained).map(|(_, p)| p).collect();
    let dirs_out = lifecycle::retire_dirs(true, dirs, &holding);
    released.extend(dirs_out.released);
    retained.extend(dirs_out.retained);
    let failed: Vec<Place> = retained.iter().map(|(_, p)| p.clone()).collect();
    let remaining: Vec<&Place> = staying.iter().chain(&retained).map(|(_, p)| p).collect();
    let owed = lines.release(released, &remaining);
    retained.extend(owed);
    record(ledger, staying.iter().chain(&retained))?;
    Ok(failed)
}

/// Write every workspace's record as `places` hold it — a workspace none of
/// them names is left with an empty one.
fn record<'a>(ledger: &mut Ledger, places: impl Iterator<Item = &'a Held> + Clone) -> io::Result<()> {
    let workspaces: BTreeSet<String> = ledger.places.iter().map(|(ws, _)| ws.clone()).collect();
    for ws in workspaces {
        let own: Vec<Place> = places.clone().filter(|(id, _)| *id == ws).map(|(_, p)| p.clone()).collect();
        ledger.write(&ws, own)?;
    }
    Ok(())
}

/// The plantings in `places`, for a message: `cwd/path`, comma-separated.
fn plantings(places: &[Place]) -> String {
    places.iter().map(|p| format!("{}/{}", p.cwd, p.path)).collect::<Vec<_>>().join(", ")
}

/// A relative path's parts, or None when it is empty, absolute, or leaves
/// the directory.
fn relative_parts(path: &str) -> Option<Vec<String>> {
    let p = Path::new(path);
    if path.is_empty() || p.is_absolute() {
        return None;
    }
    let mut parts = Vec::new();
    for component in p.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then_some(parts)
}
