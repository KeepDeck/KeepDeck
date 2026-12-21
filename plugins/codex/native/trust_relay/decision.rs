//! The decision a folder inherits, read from a `config/read` result the way
//! the Codex server decides a folder's trust (config loader
//! decision_for_dir, rust-v0.179.0): the first saved decision under the
//! folder's keys, then its checkout's, then its main checkout's, each key
//! matched only as written. The server's sandbox and approval defaults skip
//! the checkout; the two orders differ only for a subfolder of a linked
//! worktree whose worktree has an entry of its own, and there this one may
//! save untrusted where the defaults would ask: it fails closed.
use super::checkout::Lineage;
use serde_json::{json, Value};

const UNTRUSTED: &str = "untrusted";

/// Saves the decision the server would apply under `cwd`, the TUI's exact
/// spelling of the pane's folder, unless that spelling already says the
/// same, or untrusted. True when the result changed.
pub(super) fn inherit(result: &mut Value, cwd: &str, lineage: &Lineage) -> bool {
    let Some(config) = result.get_mut("config") else {
        return false;
    };
    // With other markers the server's middle folder is not the checkout.
    if !config["project_root_markers"].is_null()
        && config["project_root_markers"] != json!([".git"])
    {
        return false;
    }
    let Some(projects) = config.get_mut("projects").and_then(Value::as_object_mut) else {
        return false;
    };
    let Some(found) = lineage
        .keys()
        .iter()
        .find_map(|key| level(projects.get(key)))
        .map(str::to_owned)
    else {
        return false;
    };
    if level(projects.get(cwd)).is_some_and(|own| own == found || own == UNTRUSTED) {
        return false;
    }
    match projects.get_mut(cwd).and_then(Value::as_object_mut) {
        Some(project) => {
            project.insert("trust_level".into(), json!(found));
        }
        None => {
            projects.insert(cwd.to_owned(), json!({ "trust_level": found }));
        }
    }
    true
}

/// A saved decision, only in a form the server reads as one.
fn level(project: Option<&Value>) -> Option<&str> {
    project?["trust_level"]
        .as_str()
        .filter(|level| ["trusted", UNTRUSTED].contains(level))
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

    /// The projects after `inherit` for a pane asking from `cwd`.
    fn read(cwd: &Path, projects: Value) -> Value {
        let mut read = result(projects);
        inherit(&mut read, text(cwd), &lineage(cwd).unwrap());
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
        assert!(inherit(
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
        let spelled = repo.dir.path().join("worktree/sub");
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
        // The main checkout saved only through the /tmp link: the server
        // looks up its canonical path and its registered spelling.
        let alias = repo.dir.path().join("repo");
        let projects = json!({text(&alias): {"trust_level": "trusted"}});
        assert_eq!(read(&repo.worktree, projects.clone()), projects);
    }

    #[test]
    fn the_servers_first_key_decides_but_never_lifts_the_folders_own_untrusted() {
        let repo = repo();
        let spelled = repo.dir.path().join("worktree");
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
            json!({text(&repo.parent): {"trust_level": "untrusted"}}),
            json!({root: {"note": "no decision"}}),
            json!({root: {"trust_level": "Trusted"}}),
            json!({}),
            Value::Null,
        ] {
            let mut read = result(projects.clone());
            assert!(!inherit(&mut read, worktree, &lineage), "{projects}");
            assert_eq!(read, result(projects));
        }
        assert!(!inherit(&mut json!({}), worktree, &lineage));
        for markers in [json!([".git"]), json!([".hg"]), json!([])] {
            let mut read = result(json!({root: {"trust_level": "trusted"}}));
            read["config"]["project_root_markers"] = markers.clone();
            assert_eq!(
                inherit(&mut read, worktree, &lineage),
                markers == json!([".git"]),
                "{markers}"
            );
        }
    }
}
