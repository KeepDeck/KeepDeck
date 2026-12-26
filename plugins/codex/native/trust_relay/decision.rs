//! What a pane's TUI is told about its folder, so that it does what a TUI
//! with its own server does there.
//!
//! A saved decision is read the way the Codex server decides a folder's
//! trust (config loader decision_for_dir, rust-v0.179.0): the first one
//! under the folder's keys, then its checkout's, then its main checkout's,
//! each key matched only as written. The server's sandbox and approval
//! defaults skip the checkout; the two orders differ only for a subfolder of
//! a linked worktree whose worktree has an entry of its own, and there this
//! one may save untrusted where the defaults would ask: it fails closed.
//!
//! With no saved decision such a TUI (read_remote_project_trust with a local
//! host, rust-v0.180.0) starts at once outside git and asks inside it. It
//! never applies an untrusted folder's decision to the folders below.
use super::checkout::Lineage;
use serde_json::{json, Value};

const TRUSTED: &str = "trusted";
const UNTRUSTED: &str = "untrusted";

/// Rewrites the result for `cwd`, the TUI's exact spelling of the pane's
/// folder. True when the result changed.
pub(super) fn settle(result: &mut Value, cwd: &str, lineage: &Lineage) -> bool {
    // A folder with project settings of its own is asked about as it is.
    let has_settings = result["layers"].as_array().is_some_and(|layers| {
        layers
            .iter()
            .any(|layer| layer["name"]["type"] == "project")
    });
    let Some(config) = result.get_mut("config").filter(|config| {
        config.is_object() && (config["projects"].is_null() || config["projects"].is_object())
    }) else {
        return false;
    };
    // With other markers the server's middle folder is not the checkout, and
    // a folder outside git may still be in a project.
    let git_only = config["project_root_markers"].is_null()
        || config["project_root_markers"] == json!([".git"]);
    let found = lineage
        .keys()
        .iter()
        .find_map(|key| level(config["projects"].get(key)))
        .map(str::to_owned);
    match found {
        Some(found) => git_only && save(config, cwd, &found),
        None if has_settings => false,
        None if git_only && lineage.checkout.is_none() => save(config, cwd, TRUSTED),
        None => lift_bans_above(config, lineage),
    }
}

/// Saves a decision under `cwd`, unless that spelling already says the same,
/// or untrusted.
fn save(config: &mut Value, cwd: &str, decision: &str) -> bool {
    let own = level(config["projects"].get(cwd));
    if own.is_some_and(|own| own == decision || own == UNTRUSTED) {
        return false;
    }
    let project = &mut config["projects"][cwd];
    if !project.is_object() {
        *project = json!({});
    }
    project["trust_level"] = json!(decision);
    true
}

/// Leaves out the untrusted folders above the pane's: the TUI then asks
/// about the folder, and Codex saves the answer.
fn lift_bans_above(config: &mut Value, lineage: &Lineage) -> bool {
    let Some(projects) = config.get_mut("projects").and_then(Value::as_object_mut) else {
        return false;
    };
    let before = projects.len();
    projects.retain(|path, project| {
        level(Some(project)) != Some(UNTRUSTED) || !lineage.cwd.starts_with(path)
    });
    projects.len() != before
}

/// A saved decision, only in a form the server reads as one.
fn level(project: Option<&Value>) -> Option<&str> {
    project?["trust_level"]
        .as_str()
        .filter(|level| [TRUSTED, UNTRUSTED].contains(level))
}

#[cfg(test)]
mod tests {
    use super::super::checkout::{lineage, tests::repo};
    use super::*;
    use std::path::Path;

    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn result(projects: Value) -> Value {
        json!({"config": {"model": "m", "projects": projects}, "origins": {}})
    }

    /// The projects after `settle` for a pane asking from `cwd`.
    fn read(cwd: &Path, projects: Value) -> Value {
        let mut read = result(projects);
        settle(&mut read, text(cwd), &lineage(cwd).unwrap());
        read["config"]["projects"].take()
    }

    #[test]
    fn the_main_checkouts_decision_is_saved_under_the_folder_that_has_none() {
        let repo = repo();
        let (parent, root, worktree) = (text(&repo.parent), text(&repo.root), text(&repo.worktree));
        for level in ["trusted", "untrusted"] {
            let projects = read(
                &repo.worktree,
                json!({parent: {"trust_level": "untrusted"}, root: {"trust_level": level}}),
            );
            assert_eq!(projects[worktree], json!({"trust_level": level}));
            assert_eq!(projects[parent]["trust_level"], "untrusted");
        }
        let mut whole = result(json!({root: {"trust_level": "trusted"}}));
        assert!(settle(
            &mut whole,
            worktree,
            &lineage(&repo.worktree).unwrap()
        ));
        assert_eq!(whole["config"]["model"], "m");
        // An entry without a decision keeps its other settings.
        let projects = read(
            &repo.worktree,
            json!({worktree: {"note": "kept"}, root: {"trust_level": "trusted"}}),
        );
        assert_eq!(
            projects[worktree],
            json!({"note": "kept", "trust_level": "trusted"})
        );
    }

    #[test]
    fn a_nearer_decision_wins_over_the_main_checkouts_as_on_the_server() {
        let repo = repo();
        let root = text(&repo.root);
        // A pane asking through a link: the folder's canonical entry first.
        let spelled = repo.linked.join("worktree/sub");
        let sub = repo.worktree.join("sub");
        let projects = read(
            &spelled,
            json!({text(&sub): {"trust_level": "untrusted"}, root: {"trust_level": "trusted"}}),
        );
        assert_eq!(projects[text(&spelled)]["trust_level"], "untrusted");
        // A subfolder of an untrusted worktree.
        let projects = read(
            &sub,
            json!({text(&repo.worktree): {"trust_level": "untrusted"}, root: {"trust_level": "trusted"}}),
        );
        assert_eq!(projects[text(&sub)]["trust_level"], "untrusted");
    }

    #[test]
    fn a_decision_under_a_spelling_the_server_never_asks_counts_for_nothing() {
        let repo = repo();
        // The main checkout saved only through the link: the server
        // looks up its canonical path and its registered spelling.
        let alias = repo.linked.join("repo");
        let projects = json!({text(&alias): {"trust_level": "trusted"}});
        assert_eq!(read(&repo.worktree, projects.clone()), projects);
    }

    #[test]
    fn the_servers_first_key_decides_but_never_lifts_the_folders_own_untrusted() {
        let repo = repo();
        let spelled = repo.linked.join("worktree");
        let (canonical, asked) = (text(&repo.worktree), text(&spelled));
        let projects = read(
            &spelled,
            json!({asked: {"trust_level": "trusted"}, canonical: {"trust_level": "untrusted"}}),
        );
        assert_eq!(projects[asked]["trust_level"], "untrusted");
        let untouched =
            json!({asked: {"trust_level": "untrusted"}, canonical: {"trust_level": "trusted"}});
        assert_eq!(read(&spelled, untouched.clone()), untouched);
        // The folder's own decision is nearer than the main checkout's.
        let untouched = json!({canonical: {"trust_level": "trusted"}, text(&repo.root): {"trust_level": "untrusted"}});
        assert_eq!(read(&repo.worktree, untouched.clone()), untouched);
    }

    #[test]
    fn an_undecided_lineage_or_other_project_markers_leave_the_reply_alone() {
        let repo = repo();
        let lineage = lineage(&repo.worktree).unwrap();
        let (root, worktree) = (text(&repo.root), text(&repo.worktree));
        for projects in [
            json!({root: {"note": "no decision"}}),
            json!({root: {"trust_level": "Trusted"}}),
            json!({}),
            json!("not a table"),
            Value::Null,
        ] {
            let mut read = result(projects.clone());
            assert!(!settle(&mut read, worktree, &lineage), "{projects}");
            assert_eq!(read, result(projects));
        }
        assert!(!settle(&mut json!({}), worktree, &lineage));
        for markers in [json!([".git"]), json!([".hg"]), json!([])] {
            let mut read = result(json!({root: {"trust_level": "trusted"}}));
            read["config"]["project_root_markers"] = markers.clone();
            assert_eq!(
                settle(&mut read, worktree, &lineage),
                markers == json!([".git"]),
                "{markers}"
            );
        }
    }

    #[test]
    fn an_undecided_folder_starts_outside_git_and_is_asked_about_inside_it() {
        let repo = repo();
        let plain = repo.parent.join("plain/sub");
        std::fs::create_dir_all(&plain).unwrap();
        let (parent, beside) = (text(&repo.parent), text(&repo.root));
        let ban = json!({"trust_level": "untrusted"});
        let trusted = json!({"trust_level": "trusted"});
        // Outside git the ordinary TUI starts without a question.
        assert_eq!(
            read(&plain, json!({parent: ban})),
            json!({parent: ban, text(&plain): trusted})
        );
        assert_eq!(read(&plain, Value::Null), json!({text(&plain): trusted}));
        // Inside it only the bans above the folder go, so the TUI asks.
        for folder in [&repo.root, &repo.root.join("sub"), &repo.worktree] {
            assert_eq!(
                read(
                    folder,
                    json!({parent: ban, text(&plain): ban, "/": trusted})
                ),
                json!({text(&plain): ban, "/": trusted}),
            );
        }
        // A ban on the folder itself, or on its checkout, stays.
        for folder in [&plain, &repo.root] {
            let own = json!({parent: ban, text(folder): ban});
            assert_eq!(read(folder, own.clone()), own);
        }
        assert_eq!(
            read(&repo.root.join("sub"), json!({beside: ban}))[text(&repo.root.join("sub"))],
            ban
        );
        // Other markers can put a folder outside git in a project: ask.
        let lineage = lineage(&plain).unwrap();
        let mut other = result(json!({parent: ban}));
        other["config"]["project_root_markers"] = json!([".hg"]);
        assert!(settle(&mut other, text(&plain), &lineage));
        assert_eq!(other["config"]["projects"], json!({}));
        // The TUI already asks about a folder with settings of its own.
        let mut settings = result(json!({parent: ban}));
        settings["layers"] = json!([{"name": {"type": "project"}, "disabledReason": "add it"}]);
        assert!(!settle(&mut settings, text(&plain), &lineage));
    }
}
