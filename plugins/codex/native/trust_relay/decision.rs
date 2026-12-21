//! The decision a folder inherits, read from a `config/read` result the way
//! the Codex server decides a folder's trust (config/src/loader
//! decision_for_dir, rust-v0.179.0): the folder's own entry, then its
//! checkout's, then its main checkout's, each matched under any spelling of
//! the same path. The server's sandbox and approval defaults skip the
//! checkout; the two orders differ only for a subfolder of a linked worktree
//! whose worktree has an entry of its own, and there this one may save
//! untrusted where the defaults would ask: it fails closed.
use super::checkout::Lineage;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Saves the decision the server would apply under `cwd`, the TUI's exact
/// spelling of the pane's folder. A decision under that spelling stands,
/// unless another spelling of the folder says untrusted. True when the
/// result changed.
pub(super) fn inherit(result: &mut Value, cwd: &str, lineage: &Lineage) -> bool {
    let Some(projects) = result
        .get_mut("config")
        .and_then(|config| config.get_mut("projects"))
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    let decided: Vec<(PathBuf, &str)> = projects
        .iter()
        .filter_map(|(key, project)| {
            Some((Path::new(key).canonicalize().ok()?, level(Some(project))?))
        })
        .collect();
    let found = match level(projects.get(cwd)) {
        Some(own) => match saved(&decided, &lineage.cwd) {
            Some(UNTRUSTED) if own != UNTRUSTED => UNTRUSTED,
            _ => return false,
        },
        None => match [&lineage.cwd, &lineage.checkout, &lineage.root]
            .into_iter()
            .find_map(|path| saved(&decided, path))
        {
            Some(found) => found,
            None => return false,
        },
    }
    .to_owned();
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

const UNTRUSTED: &str = "untrusted";

fn level(project: Option<&Value>) -> Option<&str> {
    project?["trust_level"].as_str()
}

/// The decision saved for `path` under any of its spellings. Where two
/// spellings disagree, untrusted wins.
fn saved<'a>(decided: &[(PathBuf, &'a str)], path: &Path) -> Option<&'a str> {
    let mut levels = decided
        .iter()
        .filter(|(key, _)| key == path)
        .map(|(_, level)| *level);
    let first = levels.next()?;
    Some(if first == UNTRUSTED {
        first
    } else {
        levels.find(|l| *l == UNTRUSTED).unwrap_or(first)
    })
}

#[cfg(test)]
mod tests {
    use super::super::checkout::{lineage, tests::repo};
    use super::*;

    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn result(projects: Value) -> Value {
        json!({"config": {"model": "m", "projects": projects}, "origins": {}})
    }

    #[test]
    fn the_main_checkouts_decision_is_saved_under_the_folder_that_has_none() {
        let repo = repo();
        let lineage = lineage(&repo.worktree).unwrap();
        let (parent, root, worktree) = (text(&repo.parent), text(&repo.root), text(&repo.worktree));
        for level in ["trusted", "untrusted"] {
            let mut read =
                result(json!({parent: {"trust_level": "untrusted"}, root: {"trust_level": level}}));
            assert!(inherit(&mut read, worktree, &lineage), "{level}");
            assert_eq!(
                read["config"]["projects"][worktree],
                json!({"trust_level": level})
            );
            assert_eq!(
                read["config"]["projects"][parent]["trust_level"],
                "untrusted"
            );
            assert_eq!(read["config"]["model"], "m");
        }
        // The checkout saved under another spelling of its path.
        let spelled = repo.dir.path().join("repo");
        let mut read = result(json!({text(&spelled): {"trust_level": "trusted"}}));
        assert!(inherit(&mut read, worktree, &lineage));
        assert_eq!(
            read["config"]["projects"][worktree]["trust_level"],
            "trusted"
        );
        // An entry without a decision keeps its other settings.
        let mut read =
            result(json!({worktree: {"note": "kept"}, root: {"trust_level": "trusted"}}));
        assert!(inherit(&mut read, worktree, &lineage));
        assert_eq!(
            read["config"]["projects"][worktree],
            json!({"note": "kept", "trust_level": "trusted"})
        );
    }

    #[test]
    fn a_nearer_decision_wins_over_the_main_checkouts_as_on_the_server() {
        let repo = repo();
        let sub = repo.worktree.join("sub");
        let lineage = lineage(&sub).unwrap();
        let root = text(&repo.root);
        // The pane's own folder under another spelling, then its checkout.
        let spelled = repo.dir.path().join("worktree/sub");
        for (nearer, at) in [
            (text(&spelled), "the folder"),
            (text(&repo.worktree), "its checkout"),
        ] {
            let mut read = result(
                json!({nearer: {"trust_level": "untrusted"}, root: {"trust_level": "trusted"}}),
            );
            assert!(inherit(&mut read, text(&sub), &lineage), "{at}");
            assert_eq!(
                read["config"]["projects"][text(&sub)]["trust_level"],
                "untrusted",
                "{at}"
            );
        }
    }

    #[test]
    fn spellings_that_disagree_leave_the_folder_untrusted() {
        let repo = repo();
        let lineage = lineage(&repo.worktree).unwrap();
        let spelled = repo.dir.path().join("repo");
        for (first, second) in [("trusted", "untrusted"), ("untrusted", "trusted")] {
            let mut read = result(json!({
                text(&repo.root): {"trust_level": first},
                text(&spelled): {"trust_level": second},
            }));
            assert!(inherit(&mut read, text(&repo.worktree), &lineage));
            assert_eq!(
                read["config"]["projects"][text(&repo.worktree)]["trust_level"],
                "untrusted"
            );
        }
    }

    #[test]
    fn a_folders_own_trust_gives_way_only_to_its_own_untrusted_spelling() {
        let repo = repo();
        let lineage = lineage(&repo.worktree).unwrap();
        let worktree = text(&repo.worktree);
        let spelled = repo.dir.path().join("worktree");
        let mut read = result(json!({
            worktree: {"trust_level": "trusted"},
            text(&spelled): {"trust_level": "untrusted"},
        }));
        assert!(inherit(&mut read, worktree, &lineage));
        assert_eq!(
            read["config"]["projects"][worktree]["trust_level"],
            "untrusted"
        );
        // The main checkout's untrusted does not override the folder's own.
        let projects = json!({worktree: {"trust_level": "trusted"}, text(&repo.root): {"trust_level": "untrusted"}});
        let mut read = result(projects.clone());
        assert!(!inherit(&mut read, worktree, &lineage));
        assert_eq!(read, result(projects));
    }

    #[test]
    fn a_folders_own_decision_or_an_undecided_lineage_leaves_the_reply_alone() {
        let repo = repo();
        let lineage = lineage(&repo.worktree).unwrap();
        let (root, worktree) = (text(&repo.root), text(&repo.worktree));
        for projects in [
            json!({worktree: {"trust_level": "untrusted"}, root: {"trust_level": "trusted"}}),
            json!({text(&repo.parent): {"trust_level": "untrusted"}}),
            json!({root: {"note": "no decision"}}),
            json!({}),
            Value::Null,
        ] {
            let mut read = result(projects.clone());
            assert!(!inherit(&mut read, worktree, &lineage), "{projects}");
            assert_eq!(read, result(projects));
        }
        assert!(!inherit(&mut json!({}), worktree, &lineage));
    }
}
