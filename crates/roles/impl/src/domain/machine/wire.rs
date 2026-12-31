//! What crosses to the page: the catalog as the machine knows it, a change
//! as a person typed it, a create as a command's arguments say it, and what
//! a new role would come to before it is made. All are the machine's own
//! words — codes and data; the page words them.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::judge::{address, name_role};
use super::{Change, Folder, Refusal, State};
use crate::domain::catalog::{implementable, merge, Fingerprint, Problem, Pseudonym};
use crate::domain::role::{Capability, Grants, Place, Role, RoleTexts, Shape};
use crate::domain::roster::{open_to, OpenRole, HEAD};
use crate::domain::sections::{sections_of, sections_without_role, Section};

/// The catalog, once the folder was read or could not be: what every reader
/// of roles reads, and what the Settings form shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct RoleCatalog {
    /// The latest refresh included in this snapshot, within one run.
    pub revision: u32,
    pub roles: Vec<Role>,
    pub problems: Vec<Problem>,
    /// A change can be asked: false when the folder could not be read.
    pub writable: bool,
    /// The catalog's name: the fingerprint of its roles. A door's verdict
    /// names the catalog it was reached against the same way.
    pub fingerprint: Fingerprint,
    /// The roles a team with nobody on it takes, with the address each
    /// would take: a fact of the catalog alone.
    pub open_to_new: Vec<OpenRole>,
    /// The address of a team's head, whichever role holds the place — what
    /// the page says for it, and reads a seat at.
    pub head: String,
    /// The pseudonyms a role of the user's own may implement, each as it
    /// stands and numbers its holders — what the form offers to sit at.
    pub implementable: Vec<Pseudonym>,
    /// Which sections of standing instructions each role's holder is told,
    /// in their order, by the role's id: what its grants come to.
    pub sections: BTreeMap<String, Vec<Section>>,
    /// The same for a member whose role the catalog cannot account for.
    pub sections_without_role: Vec<Section>,
}

impl RoleCatalog {
    /// `roles` and what they make: their name, what an empty team takes, and
    /// what each one's holder is told.
    pub(crate) fn of(roles: Vec<Role>, problems: Vec<Problem>, writable: bool, revision: u32) -> RoleCatalog {
        let fingerprint = Fingerprint::of(&roles);
        let open_to_new = open_to(&roles, &[]);
        let sections = roles.iter().map(|role| (role.id.clone(), sections_of(&role.grants))).collect();
        RoleCatalog {
            revision,
            roles,
            problems,
            writable,
            fingerprint,
            open_to_new,
            head: HEAD.to_string(),
            implementable: implementable(),
            sections,
            sections_without_role: sections_without_role(),
        }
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
        Some(RoleCatalog::of(catalog.roles, catalog.problems, writable, self.revision))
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
    /// change, since a change made now would never show.
    pub fn stopped(last: Option<RoleCatalog>) -> RoleCatalog {
        let mut catalog = last.unwrap_or_else(|| RoleCatalog::of(merge(&BTreeMap::new()).roles, Vec::new(), false, 0));
        catalog.problems.push(Problem::CatalogStopped);
        catalog.writable = false;
        catalog
    }
}

/// A change as a person typed it: the charter's core and its details each
/// one text, a paragraph per line. Ids as typed — the machine takes them as
/// addresses are taken. A new role names none: its id is made of its label.
///
/// A form from before a charter had a core says it whole, as `charter`: all
/// of it reads as details.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum ChangeForm {
    Create {
        label: String,
        summary: String,
        #[serde(default)]
        core: String,
        #[serde(alias = "charter")]
        details: String,
        shape: Shape,
    },
    /// `grants` only for a role of the user's own; none keeps its own.
    Edit {
        id: String,
        label: String,
        summary: String,
        #[serde(default)]
        core: String,
        #[serde(alias = "charter")]
        details: String,
        grants: Option<Grants>,
    },
    Remove { id: String },
}

impl From<ChangeForm> for Change {
    fn from(form: ChangeForm) -> Change {
        match form {
            ChangeForm::Create { label, summary, core, details, shape } => Change::Create { texts: RoleTexts::typed(&label, &summary, &core, &details), shape },
            ChangeForm::Edit { id, label, summary, core, details, grants } => Change::Edit { id, texts: RoleTexts::typed(&label, &summary, &core, &details), grants },
            ChangeForm::Remove { id } => Change::Remove { id },
        }
    }
}

/// A create as a command's arguments say it: every one a flat word, as a
/// command takes its arguments. Where its holders sit is a built-in's
/// pseudonym to implement, or a standing and a numbering of its own, each
/// as the default when not said; its powers are their names as a role file
/// spells them, comma separated, none when not said. The optional `core`
/// comes first. The required `charter` holds the remaining details, or the
/// whole text for callers that omit `core`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct CommandForm {
    pub label: String,
    pub summary: String,
    pub core: Option<String>,
    pub charter: String,
    pub implements: Option<String>,
    pub standing: Option<String>,
    pub repeatable: Option<bool>,
    pub grants: Option<String>,
}

/// Why a command's arguments make no create: a fault of the form, said
/// before the catalog judges anything.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum FormFault {
    /// A pseudonym to implement, beside a standing or a numbering of its
    /// own: a role that implements one stands and is numbered as that one
    /// is.
    BothPlaces,
    /// A standing no role of one's own declares — `leads` too: a role that
    /// heads a team implements the head's pseudonym.
    UnknownStanding { given: String },
    /// A power under a name no power has.
    UnknownPower { name: String },
}

impl CommandForm {
    /// The create these arguments ask, or the first fault of the form: its
    /// place, then its powers. A blank word is one not said, as every
    /// command's optional word is.
    pub fn create(self) -> Result<ChangeForm, FormFault> {
        let CommandForm { label, summary, core, charter, implements, standing, repeatable, grants } = self;
        let said = |word: Option<String>| word.filter(|word| !word.trim().is_empty());
        let (implements, standing) = (said(implements), said(standing));
        let place = match implements {
            Some(_) if standing.is_some() || repeatable.is_some() => return Err(FormFault::BothPlaces),
            Some(pseudonym) => Place::Implements { pseudonym: address(&pseudonym) },
            None => Place::Declares {
                standing: match standing {
                    Some(given) => named(given.trim()).ok_or(FormFault::UnknownStanding { given })?,
                    None => Shape::DEFAULT_STANDING,
                },
                repeatable: repeatable.unwrap_or(Shape::DEFAULT_REPEATABLE),
            },
        };
        let mut powers = Vec::new();
        for name in grants.iter().flat_map(|names| names.split(',')).map(str::trim).filter(|name| !name.is_empty()) {
            powers.push(named::<Capability>(name).ok_or_else(|| FormFault::UnknownPower { name: name.to_string() })?);
        }
        Ok(ChangeForm::Create { label, summary, core: core.unwrap_or_default(), details: charter, shape: Shape { place, grants: powers.into_iter().collect() } })
    }
}

/// The variant of `T` under `name` as its serde name spells it — the one
/// name a role file gives it.
fn named<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_value(Value::String(name.to_string())).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::domain::catalog::Fault;
    use crate::domain::file::{FolderFault, RoleFile, Unparsed};
    use crate::domain::machine::{update, Event};
    use crate::domain::role::{Capability, DeclaredStanding, Grants, Origin, Place};

    fn loaded(files: Vec<RoleFile>) -> State {
        update(&State::default(), Event::Loaded { files: Ok(files) }).state.expect("read")
    }

    fn file(id: &str, content: &str) -> RoleFile {
        RoleFile { id: id.into(), bytes: content.as_bytes().to_vec() }
    }

    #[test]
    fn nothing_crosses_before_the_folder_is_read() {
        assert_eq!(State::default().snapshot(), None);
    }

    #[test]
    fn the_snapshot_is_the_catalog_as_the_files_make_it() {
        let files = vec![file("lead", r#"{"label":"Chief","summary":"runs it","charter":["You run it."]}"#), file("blob", "[]")];
        let state = loaded(files);
        let snapshot = state.snapshot().unwrap();
        let catalog = state.catalog().unwrap();
        assert_eq!(snapshot.fingerprint, Fingerprint::of(&catalog.roles), "named by its roles");
        assert_eq!(snapshot.open_to_new, open_to(&catalog.roles, &[]));
        assert_eq!(snapshot.head, HEAD, "the head's address, as the grammar says it");
        assert_eq!(RoleCatalog::stopped(None).head, HEAD);
        assert_eq!((snapshot.roles, snapshot.problems), (catalog.roles, catalog.problems));
        assert!(snapshot.writable);
    }

    #[test]
    fn a_role_at_the_head_s_address_is_told_what_its_own_grants_come_to() {
        let files = vec![file("chief", r#"{"label":"Chief","summary":"runs it","charter":["You run it."],"implements":"lead","grants":["assignWork"]}"#)];
        let snapshot = loaded(files).snapshot().unwrap();
        assert_eq!(snapshot.sections.len(), snapshot.roles.len());
        assert_eq!(snapshot.sections["chief"].last(), Some(&Section::AssignWork { board: false }));
        assert!(snapshot.sections["lead"].contains(&Section::AssignWork { board: true }));
    }

    #[test]
    fn a_folder_that_could_not_be_read_takes_no_change() {
        let denied = FolderFault::Failed { detail: "denied".into() };
        let state = update(&State::default(), Event::Loaded { files: Err(denied.clone()) }).state.unwrap();
        let snapshot = state.snapshot().unwrap();
        assert!(!snapshot.writable);
        assert_eq!(snapshot.problems, [Problem::FolderUnreadable { fault: denied }]);
    }

    #[test]
    fn a_catalog_that_stopped_before_it_told_any_is_the_built_ins_alone_and_takes_no_change() {
        let stopped = RoleCatalog::stopped(None);
        assert_eq!(stopped.roles, merge(&BTreeMap::new()).roles);
        assert_eq!(stopped.problems, [Problem::CatalogStopped]);
        assert!(!stopped.writable);
        assert_eq!(stopped.fingerprint, Fingerprint::of(&stopped.roles));
    }

    #[test]
    fn a_catalog_that_stopped_after_it_told_one_keeps_its_roles_and_takes_no_change() {
        let files = vec![file("docs", r#"{"label":"Docs","summary":"writes","charter":["You WRITE."]}"#), file("blob", "[]")];
        let last = loaded(files).snapshot().unwrap();
        let stopped = RoleCatalog::stopped(Some(last.clone()));
        assert_eq!(stopped.roles, last.roles, "the roles shown stay the ones the readers hold");
        assert_eq!(stopped.problems, [last.problems, vec![Problem::CatalogStopped]].concat());
        assert!(!stopped.writable);
        assert_eq!((stopped.fingerprint, stopped.open_to_new), (last.fingerprint, last.open_to_new), "the same catalog, named the same");
    }

    #[test]
    fn each_role_says_whether_a_file_stands_under_it() {
        let files = vec![file("lead", r#"{"label":"Chief","summary":"runs it","charter":["You run it."]}"#), file("reviewer", "not json"), file("docs", r#"{"label":"Docs","summary":"writes","charter":["You WRITE."]}"#)];
        let snapshot = loaded(files).snapshot().unwrap();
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
        let typed = ChangeForm::Create { label: "Docs".into(), summary: "writes".into(), core: "You WRITE.\n\n".into(), details: "You do not ship.".into(), shape: shape.clone() };
        let texts = RoleTexts { label: "Docs".into(), summary: "writes".into(), charter: vec!["You WRITE.".into(), "You do not ship.".into()], core_lines: 1 };
        assert_eq!(Change::from(typed), Change::Create { texts: texts.clone(), shape });
        let board: Grants = [Capability::ManageBoard].into_iter().collect();
        let edit = ChangeForm::Edit { id: "docs".into(), label: "Docs".into(), summary: "writes".into(), core: " You WRITE. ".into(), details: "You do not ship.".into(), grants: Some(board.clone()) };
        assert_eq!(Change::from(edit), Change::Edit { id: "docs".into(), texts, grants: Some(board) });
        assert_eq!(Change::from(ChangeForm::Remove { id: "Docs".into() }), Change::Remove { id: "Docs".into() });
    }

    #[test]
    fn a_typed_change_reads_from_the_page_s_words() {
        let json = r#"{"kind":"create","label":"Docs","summary":"writes","core":"You WRITE.","details":"You do not ship.","shape":{"place":{"kind":"declares","standing":"peer","repeatable":true},"grants":["manageBoard"]}}"#;
        let form: ChangeForm = serde_json::from_str(json).unwrap();
        let ChangeForm::Create { core, details, shape, .. } = form else { panic!("{form:?}") };
        let peer = Place::Declares { standing: DeclaredStanding::Peer, repeatable: true };
        assert_eq!((core.as_str(), details.as_str()), ("You WRITE.", "You do not ship."));
        assert_eq!((shape.place, shape.grants), (peer, [Capability::ManageBoard].into_iter().collect()));
        // A form from before a charter had a core, as those below: its
        // charter is all details.
        let edit: ChangeForm = serde_json::from_str(r#"{"kind":"edit","id":"lead","label":"L","summary":"s","charter":"c","grants":null}"#).unwrap();
        assert_eq!(edit, ChangeForm::Edit { id: "lead".into(), label: "L".into(), summary: "s".into(), core: String::new(), details: "c".into(), grants: None });
        let head: ChangeForm = serde_json::from_str(r#"{"kind":"create","label":"L","summary":"s","charter":"c","shape":{"place":{"kind":"implements","pseudonym":"lead"},"grants":[]}}"#).unwrap();
        assert!(matches!(&head, ChangeForm::Create { shape: Shape { place: Place::Implements { pseudonym }, .. }, .. } if pseudonym == "lead"), "a head of one's own");
        let create = |shape: &str| serde_json::from_str::<ChangeForm>(&format!(r#"{{"kind":"create","label":"L","summary":"s","charter":"c","shape":{shape}}}"#));
        assert!(create(r#"{"place":{"kind":"declares","standing":"leads","repeatable":false},"grants":[]}"#).is_err(), "a head implements the head's pseudonym, never declares one");
        assert!(create(r#"{"place":{"kind":"declares","standing":"boss","repeatable":false},"grants":[]}"#).is_err(), "no other standing");
        assert!(create(r#"{"place":{"kind":"declares","standing":"peer","repeatable":true}}"#).is_err(), "the page says what a role grants, none included");
        assert!(create(r#"{"repeatable":true,"standing":"peer","grants":[]}"#).is_err(), "the shape before pseudonyms is not taken");
    }

    fn command(implements: Option<&str>, standing: Option<&str>, repeatable: Option<bool>, grants: Option<&str>) -> CommandForm {
        CommandForm {
            label: "Deep Reviewer".into(),
            summary: "reads deeply".into(),
            core: None,
            charter: "You READ.\nYou do not ship.".into(),
            implements: implements.map(str::to_string),
            standing: standing.map(str::to_string),
            repeatable,
            grants: grants.map(str::to_string),
        }
    }

    fn shape_of(form: CommandForm) -> Result<Shape, FormFault> {
        match form.create()? {
            ChangeForm::Create { shape, .. } => Ok(shape),
            other => panic!("a command form makes a create: {other:?}"),
        }
    }

    #[test]
    fn a_command_s_create_says_nothing_of_its_place_or_powers_and_takes_the_defaults() {
        let made = command(None, None, None, None).create().unwrap();
        let ChangeForm::Create { label, summary, core, details, shape } = made.clone() else { panic!("{made:?}") };
        assert_eq!((label.as_str(), summary.as_str(), core.as_str(), details.as_str()), ("Deep Reviewer", "reads deeply", "", "You READ.\nYou do not ship."), "the texts as typed, the charter all details");
        assert_eq!(shape, Shape::DEFAULT);
        let texts = RoleTexts { label: "Deep Reviewer".into(), summary: "reads deeply".into(), charter: vec!["You READ.".into(), "You do not ship.".into()], core_lines: 0 };
        assert_eq!(Change::from(made), Change::Create { texts, shape: Shape::DEFAULT });
    }

    #[test]
    fn a_command_s_create_sits_at_a_pseudonym_it_implements_or_at_one_of_its_own() {
        assert_eq!(shape_of(command(Some(" Reviewer "), None, None, None)).unwrap().place, Place::Implements { pseudonym: "reviewer".into() }, "as an address is typed");
        assert_eq!(shape_of(command(None, Some("peer"), None, None)).unwrap().place, Place::Declares { standing: DeclaredStanding::Peer, repeatable: Shape::DEFAULT_REPEATABLE });
        assert_eq!(shape_of(command(None, Some(" reports "), Some(false), None)).unwrap().place, Place::Declares { standing: DeclaredStanding::Reports, repeatable: false });
        assert_eq!(shape_of(command(None, None, Some(false), None)).unwrap().place, Place::Declares { standing: Shape::DEFAULT_STANDING, repeatable: false });
    }

    #[test]
    fn a_command_s_blank_word_is_one_not_said() {
        // A client that fills what it omits with blanks names no place.
        assert_eq!(shape_of(command(Some(""), None, None, None)).unwrap(), Shape::DEFAULT);
        assert_eq!(shape_of(command(Some("  "), Some("peer"), None, None)).unwrap().place, Place::Declares { standing: DeclaredStanding::Peer, repeatable: Shape::DEFAULT_REPEATABLE });
        assert_eq!(shape_of(command(Some("reviewer"), Some(" "), None, None)).unwrap().place, Place::Implements { pseudonym: "reviewer".into() });
        assert_eq!(shape_of(command(None, None, None, Some(" "))).unwrap().grants, Grants::NONE);
    }

    #[test]
    fn a_command_s_create_is_refused_both_places_and_a_standing_no_role_of_one_s_own_declares() {
        assert_eq!(shape_of(command(Some("reviewer"), Some("reports"), None, None)), Err(FormFault::BothPlaces));
        assert_eq!(shape_of(command(Some("reviewer"), None, Some(true), None)), Err(FormFault::BothPlaces));
        // A head implements the head's pseudonym; it declares no standing.
        assert_eq!(shape_of(command(None, Some("leads"), None, None)), Err(FormFault::UnknownStanding { given: "leads".into() }));
        assert_eq!(shape_of(command(None, Some("Peer"), None, None)), Err(FormFault::UnknownStanding { given: "Peer".into() }), "as a role file spells it");
        // The place is judged before the powers.
        assert_eq!(shape_of(command(Some("reviewer"), Some("peer"), None, Some("fly"))), Err(FormFault::BothPlaces));
    }

    #[test]
    fn a_command_s_create_grants_the_powers_it_names_as_a_role_file_spells_them() {
        assert_eq!(shape_of(command(None, None, None, Some(" manageBoard ,, manageAgents "))).unwrap().grants, [Capability::ManageBoard, Capability::ManageAgents].into_iter().collect());
        assert_eq!(shape_of(command(None, None, None, Some("spawnAgents"))).unwrap().grants, [Capability::ManageAgents].into_iter().collect(), "by its old name");
        assert_eq!(shape_of(command(None, None, None, Some(""))).unwrap().grants, Grants::NONE);
        assert_eq!(shape_of(command(None, None, None, Some("manageBoard, fly"))), Err(FormFault::UnknownPower { name: "fly".into() }));
        assert_eq!(shape_of(command(None, None, None, Some("ManageBoard"))), Err(FormFault::UnknownPower { name: "ManageBoard".into() }));
        let every = [Capability::AssignWork, Capability::ManageRoster, Capability::CreateRoles, Capability::ManageAgents, Capability::ManageBoard];
        for power in every {
            let name = serde_json::to_value(power).unwrap();
            let granted = shape_of(command(None, None, None, name.as_str())).unwrap().grants;
            assert_eq!(granted, [power].into_iter().collect(), "{name}");
        }
    }

    #[test]
    fn a_command_s_create_reads_from_the_page_s_words_with_what_it_leaves_out() {
        let form: CommandForm = serde_json::from_str(r#"{"label":"Docs","summary":"writes","charter":"You WRITE."}"#).unwrap();
        assert_eq!((form.core, form.implements, form.standing, form.repeatable, form.grants), (None, None, None, None, None));
        let form: CommandForm = serde_json::from_str(r#"{"label":"Docs","summary":"writes","core":" You WRITE.\n \nYou do not ship.\n","charter":" Cite sources.","implements":"reviewer","standing":null,"repeatable":null,"grants":"manageBoard"}"#).unwrap();
        assert_eq!(form.implements.as_deref(), Some("reviewer"));
        let Change::Create { texts, .. } = Change::from(form.create().unwrap()) else { panic!("expected a create") };
        assert_eq!(texts.charter, ["You WRITE.", "You do not ship.", "Cite sources."]);
        assert_eq!(texts.core_lines, 2);
    }

    /// The catalog KeepDeck ships, as the page receives it — what the page's
    /// tests read the roles from, so the built-ins are written once, here.
    #[test]
    fn the_shipped_catalog_is_written_beside_the_exported_types() {
        let shipped = loaded(vec![]).snapshot().unwrap();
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
