//! The skills library on disk: the user's authored skills and their CRUD.
//!
//! One skill is a directory holding `SKILL.md` (assets may ride alongside),
//! under one of two scopes:
//!
//! - `<skills_root>/library/global/<skill>/`
//! - `<skills_root>/library/project/<projectId>/<skill>/`
//!
//! Nothing here derives, copies or publishes anything — that is
//! [`super::staging`]'s half. This module owns only what the user
//! authored and the rules for naming it safely.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::bundled::BundledSkill;

/// One library skill on the wire (mirrors the TS `StoredSkill`, camelCase).
/// Content rides along — skills are small and the list IS the read path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDto {
    pub scope: String,
    pub project_id: Option<String>,
    pub name: String,
    pub content: String,
}
use keepdeck_fs::{require_safe, write_atomic};

pub(crate) const SKILL_FILE: &str = "SKILL.md";

/// The library directory a scope stores its skills in.
pub(super) fn scope_dir(root: &Path, scope: &str, project_id: Option<&str>) -> Result<PathBuf, String> {
    match (scope, project_id) {
        ("global", None) => Ok(root.join("library").join("global")),
        ("project", Some(project)) => {
            require_safe(project, "project id").map_err(|e| e.to_string())?;
            Ok(root.join("library").join("project").join(project))
        }
        _ => Err(format!("invalid scope: {scope:?} (projectId {project_id:?})")),
    }
}

pub(super) fn list(root: &Path, tier: &[BundledSkill]) -> io::Result<Vec<SkillDto>> {
    let mut out = Vec::new();
    let library = root.join("library");
    for (name, content) in scope_skills(&library.join("global"))? {
        out.push(SkillDto {
            scope: "global".into(),
            project_id: None,
            name,
            content,
        });
    }
    for project in sorted_dirs(&library.join("project"))? {
        let project_id = project.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for (name, content) in scope_skills(&project)? {
            out.push(SkillDto {
                scope: "project".into(),
                project_id: Some(project_id.clone()),
                name,
                content,
            });
        }
    }
    // The bundled tier walks LAST (user content outranks app content) and
    // BOTH rows always show: sections are NAMESPACES AT REST — a same-name
    // library row does NOT hide the bundled one (the copy-source text must
    // stay reachable exactly when the user has customized). Resolution by
    // name happens only in staging, never in this list.
    for skill in tier {
        out.push(SkillDto {
            scope: "bundled".into(),
            project_id: None,
            name: skill.name.to_string(),
            content: skill.content.to_string(),
        });
    }
    Ok(out)
}

/// A closed project's own library goes. Only real folders of the library
/// lead to it: what stands behind a link is not KeepDeck's to delete, and the
/// close says so instead. Missing is fine.
pub(super) fn forget_project(root: &Path, project_id: &str) -> io::Result<()> {
    let dir = scope_dir(root, "project", Some(project_id)).map_err(io::Error::other)?;
    match fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for above in dir.ancestors().skip(1).take_while(|above| above.starts_with(root)) {
        if !fs::symlink_metadata(above)?.is_dir() {
            return Err(io::Error::other(format!("{} is not a folder of the skills library", above.display())));
        }
    }
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// `(name, SKILL.md content)` per skill directory, names alphabetical.
/// Directories without a `SKILL.md` are not skills and are skipped.
///
/// A name no WRITE could accept is still LISTED, deliberately. Filtering it here
/// was tried and reverted: `collect_sources` in `staging` walks the same
/// directories WITHOUT the filter, so a hidden `my.skill` kept reaching every
/// agent while the app denied it existed.
///
/// Listing it does not make it manageable — [`save`], [`delete`] and [`rename`]
/// all open with [`require_safe`], so every operation on it refuses. The trade is
/// only between a skill the user can SEE and get a refusal for, and one that is
/// invisible while still being handed to their agents. The first is the lesser
/// evil; making such a directory editable would mean relaxing `require_safe`,
/// which is a path-safety rule and not up for it.
///
/// The SKILL.md is read the one way staging reads it ([`super::tree`]): one
/// that is a link, no file, too large or not text is no skill here either, so
/// the list never shows what staging would refuse, nor waits on a FIFO.
fn scope_skills(dir: &Path) -> io::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for skill in sorted_dirs(dir)? {
        let Ok(Some(content)) = super::tree::read_skill_file(&skill) else {
            continue;
        };
        let name = skill.file_name().unwrap_or_default().to_string_lossy().into_owned();
        out.push((name, content));
    }
    Ok(out)
}

/// Subdirectories of `dir`, name-sorted; a missing `dir` is just empty.
/// The listing is the shared one (`keepdeck_fs`); the io error type is the
/// library's own.
pub(super) fn sorted_dirs(dir: &Path) -> io::Result<Vec<PathBuf>> {
    keepdeck_fs::sorted_dirs(dir)
}

pub(super) fn save(scope_dir: &Path, name: &str, content: &str) -> io::Result<()> {
    require_safe(name, "skill name").map_err(io::Error::other)?;
    write_atomic(&scope_dir.join(name).join(SKILL_FILE), content.as_bytes())
}

/// Write a skill that must NOT already exist.
///
/// Its own operation rather than a flag on [`save`], because the two differ in
/// what they are allowed to destroy. The webview checks a new name against the
/// library it listed, but that list is empty whenever the backend read failed —
/// and then every name looks free, so the write would silently destroy the
/// skill it collided with.
///
/// "Taken" means a readable skill is there: the SKILL.md, matching what
/// [`scope_skills`] counts as a skill. [`rename`] refuses on the DIRECTORY
/// instead, so a leftover directory with no SKILL.md blocks a rename and
/// accepts a create — deliberate, since a create can fill it in and a rename
/// would bury whatever else it holds.
pub(super) fn create(scope_dir: &Path, name: &str, content: &str) -> io::Result<()> {
    require_safe(name, "skill name").map_err(io::Error::other)?;
    if scope_dir.join(name).join(SKILL_FILE).exists() {
        return Err(io::Error::other(format!(
            "a skill named {name:?} already exists"
        )));
    }
    save(scope_dir, name, content)
}

pub(super) fn delete(scope_dir: &Path, name: &str) -> io::Result<()> {
    require_safe(name, "skill name").map_err(io::Error::other)?;
    match fs::remove_dir_all(scope_dir.join(name)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

pub(super) fn rename(scope_dir: &Path, from: &str, to: &str) -> io::Result<()> {
    require_safe(from, "skill name").map_err(io::Error::other)?;
    require_safe(to, "skill name").map_err(io::Error::other)?;
    let target = scope_dir.join(to);
    if target.exists() {
        return Err(io::Error::other(format!("a skill named {to:?} already exists")));
    }
    fs::rename(scope_dir.join(from), target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills::test_support::{global, root, project};

    #[test]
    fn list_shows_a_directory_no_write_could_touch() {
        // Hiding it was tried and reverted: staging does NOT filter, so a hidden
        // directory kept reaching every agent while the app denied it existed, and
        // `remove` — gated on the listing — could not delete it either. Listed, the
        // user sees it and every write says loudly why it refuses.
        let (_tmp, root) = root();
        let scope = global(&root);
        save(&scope, "review", "fine").unwrap();
        // Written past `save`, the way a hand edit or another tool would.
        let hostile = scope.join("my.skill");
        fs::create_dir_all(&hostile).unwrap();
        fs::write(hostile.join(SKILL_FILE), "hand made").unwrap();

        let names: Vec<String> = list(&root, &[]).unwrap().into_iter().map(|s| s.name).collect();

        assert_eq!(names, vec!["my.skill".to_string(), "review".to_string()]);
        // And a write against it refuses in words the user can act on.
        assert!(save(&scope, "my.skill", "x").unwrap_err().to_string().contains("unsafe"));
    }

    #[test]
    fn forgetting_a_project_takes_its_own_skills_and_nothing_else() {
        let (tmp, root) = root();
        for scope in [global(&root), project(&root, "ws-a"), project(&root, "ws-b")] {
            save(&scope, "review", "kept").unwrap();
        }
        for hostile in ["", "..", "ws-b/review", "../global"] {
            assert!(forget_project(&root, hostile).is_err(), "{hostile:?} is no project id");
        }

        forget_project(&root, "ws-a").unwrap();
        forget_project(&root, "ws-a").expect("a retry finds nothing left");

        assert!(!project(&root, "ws-a").exists());
        assert!(global(&root).join("review").join(SKILL_FILE).is_file());
        assert!(project(&root, "ws-b").join("review").join(SKILL_FILE).is_file());

        // A library folder swapped for a link leads into someone else's files.
        let elsewhere = tmp.path().join("elsewhere");
        fs::rename(root.join("library").join("project"), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join("library").join("project")).unwrap();
        assert!(forget_project(&root, "ws-b").is_err());
        assert!(elsewhere.join("ws-b").join("review").join(SKILL_FILE).is_file());
    }

    #[test]
    fn save_list_roundtrip_orders_global_before_projects() {
        let (_tmp, root) = root();
        save(&project(&root, "ws-2"), "review", "project two").unwrap();
        save(&global(&root), "review", "global review").unwrap();
        save(&global(&root), "deploy", "global deploy").unwrap();

        let all = list(&root, &[]).unwrap();
        let brief: Vec<(&str, Option<&str>, &str)> = all
            .iter()
            .map(|s| (s.scope.as_str(), s.project_id.as_deref(), s.name.as_str()))
            .collect();
        assert_eq!(
            brief,
            vec![
                ("global", None, "deploy"),
                ("global", None, "review"),
                ("project", Some("ws-2"), "review"),
            ]
        );
        assert_eq!(all[1].content, "global review");

        // The wire shape the webview reads — pin the camelCase field.
        let json = serde_json::to_value(&all[2]).unwrap();
        assert_eq!(json["projectId"], "ws-2");
        assert_eq!(json["scope"], "project");
    }

    #[test]
    fn unsafe_names_are_refused() {
        let (_tmp, root) = root();
        for bad in ["", "../evil", "a/b", ".hidden", "-lead", &"x".repeat(65)] {
            assert!(save(&global(&root), bad, "x").is_err(), "accepted {bad:?}");
        }
        assert!(scope_dir(&root, "project", Some("../up")).is_err());
        assert!(scope_dir(&root, "project", None).is_err());
        assert!(scope_dir(&root, "other", None).is_err());
    }

    #[test]
    fn rename_moves_the_whole_directory_and_refuses_collisions() {
        let (_tmp, root) = root();
        save(&global(&root), "review", "content").unwrap();
        fs::write(global(&root).join("review").join("notes.txt"), "asset").unwrap();
        save(&global(&root), "deploy", "other").unwrap();

        rename(&global(&root), "review", "deep-review").unwrap();
        let moved = global(&root).join("deep-review");
        assert_eq!(fs::read_to_string(moved.join(SKILL_FILE)).unwrap(), "content");
        assert_eq!(fs::read_to_string(moved.join("notes.txt")).unwrap(), "asset");
        assert!(!global(&root).join("review").exists());

        // Onto an existing skill — refused, both survive untouched.
        assert!(rename(&global(&root), "deep-review", "deploy").is_err());
        assert!(moved.exists());
        assert_eq!(
            fs::read_to_string(global(&root).join("deploy").join(SKILL_FILE)).unwrap(),
            "other",
        );
        assert!(rename(&global(&root), "deep-review", "../up").is_err());
    }

    #[test]
    fn save_overwrites_and_delete_removes() {
        let (_tmp, root) = root();
        save(&global(&root), "review", "v1").unwrap();
        save(&global(&root), "review", "v2").unwrap();
        assert_eq!(list(&root, &[]).unwrap()[0].content, "v2");

        delete(&global(&root), "review").unwrap();
        assert!(list(&root, &[]).unwrap().is_empty());
        delete(&global(&root), "review").unwrap(); // missing is fine
    }

    #[test]
    fn create_refuses_a_name_that_is_taken_but_save_still_overwrites() {
        // The webview gates a create on the library it listed, and that list
        // degrades to empty whenever the backend read fails — so every name
        // looks free and the write lands on top of a real skill. An edit of an
        // existing skill is a legitimate overwrite and must stay one.
        let (_tmp, root) = root();
        create(&global(&root), "review", "original").unwrap();

        let err = create(&global(&root), "review", "clobber").unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err}");
        assert_eq!(list(&root, &[]).unwrap()[0].content, "original");

        save(&global(&root), "review", "edited").unwrap();
        assert_eq!(list(&root, &[]).unwrap()[0].content, "edited");
    }

    #[test]
    fn create_refuses_unsafe_names_like_save() {
        let (_tmp, root) = root();
        assert!(create(&global(&root), "../escape", "x").is_err());
    }
}
