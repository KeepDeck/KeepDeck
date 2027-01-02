//! Format 1 called a project a workspace. Its keys and tags are renamed where
//! an entry names a project, and nowhere else: a deck row, a reason and every
//! id are carried as they were written. What does not fit is left for the
//! decoding to drop.

use serde_json::Value;

pub(super) fn entry(entry: &mut Value) {
    owner(Some(entry));
    if let Some(work) = entry.get_mut("work") {
        self::work(work);
    }
    for sent in list(entry.get_mut("commands")) {
        if let Some(cmd) = sent.pointer_mut("/command/cmd") {
            self::cmd(cmd);
        }
    }
}

/// A receipt names no format: the key it has says which one it is.
pub(super) fn receipt(receipt: &mut Value) {
    if receipt.get("workspace").is_some() {
        owner(Some(receipt));
    }
}

fn work(work: &mut Value) {
    match kind(work) {
        "manageWorktree" => owner(work.get_mut("request")),
        "close" => {
            if let Some(target) = work.get_mut("target").filter(|target| kind(target) == "workspace") {
                target["kind"] = "project".into();
            }
            for removal in list(work.get_mut("removals")) {
                owner(removal.get_mut("owner"));
            }
        }
        _ => {}
    }
}

fn cmd(cmd: &mut Value) {
    owner(Some(cmd));
    match kind(cmd) {
        "addWorkspace" => cmd["kind"] = "addProject".into(),
        "applyWorkspaceEdit" => cmd["kind"] = "applyProjectEdit".into(),
        "removeWorkspace" => cmd["kind"] = "removeProject".into(),
        "beginFresh" => owner(cmd.pointer_mut("/change/target")),
        "setWake" | "probeDir" | "preparePlan" | "measure" | "readRegistry" => owner(cmd.get_mut("target")),
        "openPane" => {
            owner(cmd.get_mut("target"));
            owner(cmd.get_mut("owner"));
        }
        _ => {}
    }
}

/// The key of the project an object belongs to. Format 1 knew no `project`.
fn owner(of: Option<&mut Value>) {
    let Some(object) = of.and_then(Value::as_object_mut) else { return };
    object.remove("project");
    if let Some(id) = object.remove("workspace") {
        object.insert("project".into(), id);
    }
}

fn kind(of: &Value) -> &str {
    of.get("kind").and_then(Value::as_str).unwrap_or_default()
}

fn list(of: Option<&mut Value>) -> impl Iterator<Item = &mut Value> {
    of.and_then(Value::as_array_mut).into_iter().flatten()
}
