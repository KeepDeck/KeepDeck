//! The board files the database replaced (`ws/<workspaceId>/board.json`):
//! read once by the move into the database, then kept as
//! `board.pre-db.json` copies, and removed with their workspace. A
//! workspace id is a PATH SEGMENT, judged by the one shared wall.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::infrastructure::store::LegacyBoard;

const BOARD_FILE: &str = "board.json";

/// The copy each board file becomes once the boards live in the database.
pub const PRE_DB_COPY: &str = "pre-db";

/// Every board file under `root`, read at once for the move — all of them
/// or the reason none could be read. A copy beside a board is no board.
pub fn legacy_boards(root: &Path) -> Result<Vec<LegacyBoard>, String> {
    let ws_dir = root.join("ws");
    let entries = match fs::read_dir(&ws_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("reading {} failed: {e}", ws_dir.display())),
    };
    let mut boards = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("reading {} failed: {e}", ws_dir.display()))?;
        let Some(workspace) = entry.file_name().to_str().map(str::to_string) else { continue };
        if !keepdeck_fs::is_safe_segment(&workspace) {
            continue;
        }
        let path = board_path(root, &workspace);
        match fs::read_to_string(&path) {
            Ok(json) => boards.push(LegacyBoard { checksum: checksum(&json), workspace, json }),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("reading {} failed: {e}", path.display())),
        }
    }
    boards.sort_by(|a, b| a.workspace.cmp(&b.workspace));
    Ok(boards)
}

/// The board file of `board` becomes its `board.pre-db.json` copy. A copy
/// already there (a retire cut short after it) is the first one, and stays.
pub fn retire(root: &Path, board: &LegacyBoard) -> Result<(), String> {
    let file = board_path(root, &board.workspace);
    let copy = file.with_file_name(format!("board.{PRE_DB_COPY}.json"));
    // The first copy kept is the one that stays. A board.json found beside
    // it is a leftover of the same move (no build ever goes back to writing
    // the files), so it is not kept.
    if !copy.exists() {
        keepdeck_fs::write_atomic(&copy, board.json.as_bytes()).map_err(|e| format!("keeping the copy of {}'s board failed: {e}", board.workspace))?;
    }
    fs::remove_file(&file).map_err(|e| format!("retiring the board file of {} failed: {e}", board.workspace))
}

/// A workspace's board files under `root` go; absent is gone.
pub fn remove(root: &Path, workspace: &str) -> Result<(), String> {
    match fs::remove_dir_all(root.join("ws").join(workspace)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("dropping the task board for {workspace} failed: {e}")),
    }
}

/// Whether `workspace` has files under `root`.
pub fn stand(root: &Path, workspace: &str) -> bool {
    fs::symlink_metadata(root.join("ws").join(workspace)).is_ok()
}

/// The workspace id arrives from outside and becomes a path segment: judged
/// by the ONE shared wall, or `../../x` would read and delete outside the
/// store.
pub fn require_safe(workspace: &str) -> Result<(), String> {
    if keepdeck_fs::is_safe_segment(workspace) {
        Ok(())
    } else {
        Err(format!("unsafe workspace id: {workspace:?}"))
    }
}

/// The checksum the move keeps for each source file.
pub fn checksum(json: &str) -> String {
    Sha256::digest(json.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn board_path(root: &Path, workspace: &str) -> PathBuf {
    root.join("ws").join(workspace).join(BOARD_FILE)
}
