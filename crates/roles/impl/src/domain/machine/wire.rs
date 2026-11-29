//! What crosses to the page: the catalog as the machine knows it, a change
//! as a person typed it, and what a new role would come to before it is
//! made. All are the machine's own words — codes and data; the page words
//! them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::judge::name_role;
use super::{Change, Folder, Refusal, State};
use crate::domain::catalog::{implementable, merge, Fingerprint, Problem, Pseudonym};
use crate::domain::role::{Grants, Place, Role, RoleTexts, Shape};
use crate::domain::roster::{open_to, OpenRole, HEAD};

/// The catalog, once the folder was read or could not be: what every reader
/// of roles reads, what the Settings form shows, and the brief the teams
/// are owed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct RoleCatalog {
    pub roles: Vec<Role>,
    pub problems: Vec<Problem>,
    /// A change can be asked: false when the folder could not be read.
    pub writable: bool,
    /// The catalog's name: the fingerprint of its roles. A door's verdict
    /// names the catalog it was reached against the same way; the page
    /// hands it back once a brief with it reached someone.
    pub fingerprint: Fingerprint,
    /// The teams are owed a brief with this catalog.
    pub brief_owed: bool,
    /// The roles a team with nobody on it takes, with the address each
    /// would take: a fact of the catalog alone.
    pub open_to_new: Vec<OpenRole>,
    /// The address of a team's head, whichever role holds the place — what
    /// the page says for it, and reads a seat at.
    pub head: String,
    /// The pseudonyms a role of the user's own may implement, each as it
    /// stands and numbers its holders — what the form offers to sit at.
    pub implementable: Vec<Pseudonym>,
}

impl RoleCatalog {
    /// `roles` and what they make: their name, and what an empty team takes.
    pub(crate) fn of(roles: Vec<Role>, problems: Vec<Problem>, writable: bool, brief_owed: bool) -> RoleCatalog {
        let fingerprint = Fingerprint::of(&roles);
        let open_to_new = open_to(&roles, &[]);
        RoleCatalog { roles, problems, writable, fingerprint, brief_owed, open_to_new, head: HEAD.to_string(), implementable: implementable() }
    }
}

/// What a new role under a label at a place would come to, asked before it
/// is made — judged as the create judges its name and place, against the
/// folder as last read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Preview {
    /// It would be `id`, its holders sitting at `pseudonym` — numbered,
    /// for one that numbers them.
    Named { id: String, pseudonym: Pseudonym },
    /// A create would be refused so — as the folder stands now; the save is
    /// judged again.
    Refused { refusal: Refusal },
    /// The catalog stopped, and nothing can be made this run.
    NotRunning,
}

impl State {
    /// The catalog as it crosses to the page — none before the folder is read.
    pub fn snapshot(&self) -> Option<RoleCatalog> {
        let catalog = self.catalog()?;
        let writable = !matches!(self.folder, Folder::Unreadable { .. });
        Some(RoleCatalog::of(catalog.roles, catalog.problems, writable, self.rebrief().is_some()))
    }

    /// What a create of a role under `label` at `place` would come to, by
    /// the gate a create passes: none while the folder is unread, which a
    /// create waits for too, or while a write is under way — its files are
    /// the folder as it was until the write is read back; refused when it
    /// could not be read; else its name and place judged by the create's
    /// own step. The label is taken as a create takes it, tidied.
    pub fn preview(&self, label: &str, place: &Place) -> Option<Preview> {
        let entries = match &self.folder {
            Folder::Unread => return None,
            Folder::Unreadable { .. } => return Some(Preview::Refused { refusal: Refusal::FolderUnreadable }),
            Folder::Known { .. } if self.writing.is_some() => return None,
            Folder::Known { entries, .. } => entries,
        };
        Some(match name_role(entries, label.trim(), place) {
            Ok(named) => Preview::Named { id: named.id, pseudonym: named.pseudonym },
            Err(refusal) => Preview::Refused { refusal },
        })
    }
}

impl RoleCatalog {
    /// The catalog once the page can be told no more: the `last` it was told
    /// — the built-ins alone when it was told none, so every reader of roles,
    /// waiting for a first catalog, still gets one — said stopped, taking no
    /// change and owing no brief, since a change made now would never show.
    pub fn stopped(last: Option<RoleCatalog>) -> RoleCatalog {
        let (roles, mut problems) = match last {
            Some(last) => (last.roles, last.problems),
            None => (merge(&BTreeMap::new()).roles, Vec::new()),
        };
        problems.push(Problem::CatalogStopped);
        RoleCatalog::of(roles, problems, false, false)
    }
}

/// A change as a person typed it: the charter one text, a paragraph per
/// line. Ids as typed — the machine takes them as addresses are taken. A
/// new role names none: its id is made of its label.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum ChangeForm {
    Create { label: String, summary: String, charter: String, shape: Shape },
    /// `grants` only for a role of the user's own; none keeps its own.
    Edit { id: String, label: String, summary: String, charter: String, grants: Option<Grants> },
    Remove { id: String },
}

impl From<ChangeForm> for Change {
    fn from(form: ChangeForm) -> Change {
        match form {
            ChangeForm::Create { label, summary, charter, shape } => Change::Create { texts: RoleTexts::typed(&label, &summary, &charter), shape },
            ChangeForm::Edit { id, label, summary, charter, grants } => Change::Edit { id, texts: RoleTexts::typed(&label, &summary, &charter), grants },
            ChangeForm::Remove { id } => Change::Remove { id },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::domain::catalog::Fault;
    use crate::domain::file::{FolderFault, RoleFile, Unparsed};
    use crate::domain::machine::{update, Event};
    use crate::domain::role::{Capability, DeclaredStanding, Grants, Origin, Place};

    fn loaded(files: Vec<RoleFile>, briefed: Option<Fingerprint>) -> State {
        update(&State::default(), Event::Loaded { files: Ok(files), briefed }).state.expect("read")
    }

    fn file(id: &str, content: &str) -> RoleFile {
        RoleFile { id: id.into(), bytes: content.as_bytes().to_vec() }
    }

    fn shipped() -> Fingerprint {
        Fingerprint::of(&merge(&BTreeMap::new()).roles)
    }

    #[test]
    fn nothing_crosses_before_the_folder_is_read() {
        assert_eq!(State::default().snapshot(), None);
    }

    #[test]
    fn the_snapshot_is_the_catalog_with_the_brief_owed() {
        let files = vec![file("lead", r#"{"label":"Chief","summary":"runs it","charter":["You run it."]}"#), file("blob", "[]")];
        let state = loaded(files, Some(shipped()));
        let snapshot = state.snapshot().unwrap();
        let catalog = state.catalog().unwrap();
        assert_eq!(snapshot.fingerprint, Fingerprint::of(&catalog.roles), "named by its roles");
        assert_eq!(snapshot.open_to_new, open_to(&catalog.roles, &[]));
        assert_eq!(snapshot.head, HEAD, "the head's address, as the grammar says it");
        assert_eq!(RoleCatalog::stopped(None).head, HEAD);
        assert_eq!((snapshot.roles, snapshot.problems), (catalog.roles, catalog.problems));
        assert!(snapshot.writable);
        assert_eq!(snapshot.brief_owed.then_some(snapshot.fingerprint), state.rebrief());
        assert!(state.rebrief().is_some(), "the lead's texts changed while closed");
        assert!(!loaded(vec![], Some(shipped())).snapshot().unwrap().brief_owed, "briefed with it already");
    }

    #[test]
    fn a_folder_that_could_not_be_read_takes_no_change_and_owes_no_brief() {
        let denied = FolderFault::Failed { detail: "denied".into() };
        let state = update(&State::default(), Event::Loaded { files: Err(denied.clone()), briefed: None }).state.unwrap();
        let snapshot = state.snapshot().unwrap();
        assert!(!snapshot.writable);
        assert!(!snapshot.brief_owed);
        assert_eq!(snapshot.problems, [Problem::FolderUnreadable { fault: denied }]);
    }

    #[test]
    fn a_catalog_that_stopped_before_it_told_any_is_the_built_ins_alone_and_takes_no_change() {
        let stopped = RoleCatalog::stopped(None);
        assert_eq!(stopped.roles, merge(&BTreeMap::new()).roles);
        assert_eq!(stopped.problems, [Problem::CatalogStopped]);
        assert!(!stopped.writable);
        assert!(!stopped.brief_owed);
        assert_eq!(stopped.fingerprint, Fingerprint::of(&stopped.roles));
    }

    #[test]
    fn a_catalog_that_stopped_after_it_told_one_keeps_its_roles_and_takes_no_change() {
        let files = vec![file("docs", r#"{"label":"Docs","summary":"writes","charter":["You WRITE."]}"#), file("blob", "[]")];
        let last = loaded(files, Some(shipped())).snapshot().unwrap();
        let stopped = RoleCatalog::stopped(Some(last.clone()));
        assert_eq!(stopped.roles, last.roles, "the roles shown stay the ones the readers hold");
        assert_eq!(stopped.problems, [last.problems, vec![Problem::CatalogStopped]].concat());
        assert!(!stopped.writable);
        assert!(!stopped.brief_owed, "no brief is owed for a catalog nobody can change");
        assert_eq!((stopped.fingerprint, stopped.open_to_new), (last.fingerprint, last.open_to_new), "the same catalog, named the same");
    }

    #[test]
    fn each_role_says_whether_a_file_stands_under_it() {
        let files = vec![file("lead", r#"{"label":"Chief","summary":"runs it","charter":["You run it."]}"#), file("reviewer", "not json"), file("docs", r#"{"label":"Docs","summary":"writes","charter":["You WRITE."]}"#)];
        let snapshot = loaded(files, None).snapshot().unwrap();
        let stored = |id: &str| snapshot.roles.iter().find(|role| role.id == id).map(|role| (role.origin, role.stored));
        assert_eq!(stored("lead"), Some((Origin::Edited, true)));
        assert_eq!(stored("reviewer"), Some((Origin::BuiltIn, true)), "a file that briefs nobody still stands — a reset removes it");
        assert_eq!(stored("tester"), Some((Origin::BuiltIn, false)));
        assert_eq!(stored("docs"), Some((Origin::Own, true)));
        assert!(snapshot.problems.contains(&Problem::BuiltInUnreadable { id: "reviewer".into(), fault: Fault::Unparsed(Unparsed::NotJson) }));
    }

    #[test]
    fn a_typed_change_takes_its_charter_a_paragraph_per_line() {
        let shape = Shape { place: Place::Declares { standing: DeclaredStanding::Peer, repeatable: false }, grants: Grants::NONE };
        let typed = ChangeForm::Create { label: "Docs".into(), summary: "writes".into(), charter: "You WRITE.\n\nYou do not ship.".into(), shape: shape.clone() };
        let texts = RoleTexts { label: "Docs".into(), summary: "writes".into(), charter: vec!["You WRITE.".into(), "You do not ship.".into()] };
        assert_eq!(Change::from(typed), Change::Create { texts: texts.clone(), shape });
        let board: Grants = [Capability::ManageBoard].into_iter().collect();
        let edit = ChangeForm::Edit { id: "docs".into(), label: "Docs".into(), summary: "writes".into(), charter: " You WRITE. \nYou do not ship.".into(), grants: Some(board.clone()) };
        assert_eq!(Change::from(edit), Change::Edit { id: "docs".into(), texts, grants: Some(board) });
        assert_eq!(Change::from(ChangeForm::Remove { id: "Docs".into() }), Change::Remove { id: "Docs".into() });
    }

    #[test]
    fn a_typed_change_reads_from_the_page_s_words() {
        let json = r#"{"kind":"create","label":"Docs","summary":"writes","charter":"You WRITE.","shape":{"place":{"kind":"declares","standing":"peer","repeatable":true},"grants":["manageBoard"]}}"#;
        let form: ChangeForm = serde_json::from_str(json).unwrap();
        let ChangeForm::Create { shape, .. } = form else { panic!("{form:?}") };
        let peer = Place::Declares { standing: DeclaredStanding::Peer, repeatable: true };
        assert_eq!((shape.place, shape.grants), (peer, [Capability::ManageBoard].into_iter().collect()));
        let edit: ChangeForm = serde_json::from_str(r#"{"kind":"edit","id":"lead","label":"L","summary":"s","charter":"c","grants":null}"#).unwrap();
        assert!(matches!(edit, ChangeForm::Edit { grants: None, .. }));
        let head: ChangeForm = serde_json::from_str(r#"{"kind":"create","label":"L","summary":"s","charter":"c","shape":{"place":{"kind":"implements","pseudonym":"lead"},"grants":[]}}"#).unwrap();
        assert!(matches!(&head, ChangeForm::Create { shape: Shape { place: Place::Implements { pseudonym }, .. }, .. } if pseudonym == "lead"), "a head of one's own");
        let create = |shape: &str| serde_json::from_str::<ChangeForm>(&format!(r#"{{"kind":"create","label":"L","summary":"s","charter":"c","shape":{shape}}}"#));
        assert!(create(r#"{"place":{"kind":"declares","standing":"leads","repeatable":false},"grants":[]}"#).is_err(), "a head implements the head's pseudonym, never declares one");
        assert!(create(r#"{"place":{"kind":"declares","standing":"boss","repeatable":false},"grants":[]}"#).is_err(), "no other standing");
        assert!(create(r#"{"place":{"kind":"declares","standing":"peer","repeatable":true}}"#).is_err(), "the page says what a role grants, none included");
        assert!(create(r#"{"repeatable":true,"standing":"peer","grants":[]}"#).is_err(), "the shape before pseudonyms is not taken");
    }

    /// The catalog KeepDeck ships, as the page receives it — what the page's
    /// tests read the roles from, so the built-ins are written once, here.
    #[test]
    fn the_shipped_catalog_is_written_beside_the_exported_types() {
        let shipped = loaded(vec![], Some(shipped())).snapshot().unwrap();
        let text = format!(
            "// Written by the roles crate's test `the_shipped_catalog_is_written_beside_the_exported_types`. Do not edit.\n\nimport type {{ RoleCatalog }} from \"./RoleCatalog\";\n\n/** The catalog with no role files: the built-ins, as the page receives them. */\nexport const shipped: RoleCatalog = {};\n",
            serde_json::to_string_pretty(&shipped).expect("json")
        );
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("roles");
        let path = dir.join("catalogExamples.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&path, text).expect("written");
        }
    }
}
