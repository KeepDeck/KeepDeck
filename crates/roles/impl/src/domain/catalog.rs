//! The user's role files merged over the built-ins.
//!
//! One mechanism serves both wants. A file whose id names a BUILT-IN role is
//! an edit of its texts — label, summary, charter — and nothing else:
//! `repeatable` and `standing` are what the rules run on, so a file may
//! rewrite what a role SAYS but never what it IS. A file with a new id is a
//! role of the user's own. Deleting the file is the reset, in both cases.
//!
//! A bad file costs only itself: the merge always answers with a whole
//! catalog, because a typo in one file must not take the teams down with it
//! — and every refusal is NAMED, because the person who can fix a file is
//! the one reading them.

use std::collections::BTreeMap;

use serde::Serialize;
use sha2::{Digest, Sha256};
use ts_rs::TS;

use super::builtin::{built_in, BUILT_INS};
use super::check::{id_problem, texts_problem, IdProblem, TextProblem};
use super::file::{Entry, Field, FolderFault, Unparsed};
use super::role::{Origin, Role, RoleTexts, Shape, Standing};

/// The catalog the files make: the built-ins in their order, edited where a
/// file names them, then the roles of the user's own by id — the order the
/// pickers show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    pub roles: Vec<Role>,
    pub problems: Vec<Problem>,
}

/// What the catalog could not make of the folder — said to the person who
/// can fix it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Problem {
    /// The file under `id` — no built-in's — briefs nobody, and why: a file
    /// no role stands for, left to be fixed or removed.
    Unreadable { id: String, fault: Fault },
    /// A built-in's file briefs nobody, and why: the built-in keeps its
    /// shipped texts.
    BuiltInUnreadable { id: String, fault: Fault },
    /// A built-in's file also set what the deck decides for it — ignored,
    /// while its texts still apply.
    ShapeIgnored { id: String },
    /// The folder could not be read back after the last write: the catalog
    /// is the files as last read, with that write applied.
    NotReadBack,
    /// The folder could not be read when the catalog started: the built-ins
    /// stand alone, and nothing is written.
    FolderUnreadable { fault: FolderFault },
    /// The catalog stopped before it read the folder: the built-ins stand
    /// alone, and nothing is written.
    CatalogStopped,
}

/// Why a file briefs nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind", content = "code")]
#[ts(export, export_to = "roles/")]
pub enum Fault {
    Unparsed(Unparsed),
    BadId(IdProblem),
    /// `repeatable` is not true or false.
    BadRepeatable,
    /// `standing` is not "reports" or "peer": a team's lead stays the
    /// built-in one.
    BadStanding,
    BadTexts(TextProblem),
}

/// A role of the user's own, as its file makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnRole {
    pub texts: RoleTexts,
    pub shape: Shape,
}

/// What the file under `id` — an id no built-in has — makes, or why it
/// makes nothing. Absent fields read as [`Shape::DEFAULT`].
pub fn own_role(id: &str, entry: &Entry) -> Result<OwnRole, Fault> {
    if let Some(problem) = id_problem(id) {
        return Err(Fault::BadId(problem));
    }
    let record = match entry {
        Entry::Unparsed(why) => return Err(Fault::Unparsed(*why)),
        Entry::Record(record) => record,
    };
    let repeatable = match record.repeatable {
        Field::Absent => Shape::DEFAULT.repeatable,
        Field::Valid(repeatable) => repeatable,
        Field::Invalid => return Err(Fault::BadRepeatable),
    };
    let standing = match record.standing {
        Field::Absent => Shape::DEFAULT.standing,
        Field::Valid(standing) => standing,
        Field::Invalid => return Err(Fault::BadStanding),
    };
    if let Some(problem) = texts_problem(&record.texts) {
        return Err(Fault::BadTexts(problem));
    }
    Ok(OwnRole { texts: record.texts.clone(), shape: Shape { repeatable, standing } })
}

/// The catalog `entries` make, keyed by the id each file's name carries.
pub fn merge(entries: &BTreeMap<String, Entry>) -> Catalog {
    let mut problems = Vec::new();
    let mut roles = Vec::new();
    for shipped in BUILT_INS {
        let id = shipped.id.to_string();
        let texts = match entries.get(shipped.id) {
            None => None,
            Some(Entry::Unparsed(why)) => {
                problems.push(Problem::BuiltInUnreadable { id, fault: Fault::Unparsed(*why) });
                None
            }
            Some(Entry::Record(record)) => {
                // Said before the texts are judged: a file that is nothing
                // but these fields would otherwise hear only that its label
                // is missing, and never that the one thing it did say was
                // ignored.
                if record.repeatable != Field::Absent || record.standing != Field::Absent {
                    problems.push(Problem::ShapeIgnored { id: id.clone() });
                }
                match texts_problem(&record.texts) {
                    Some(problem) => {
                        problems.push(Problem::BuiltInUnreadable { id, fault: Fault::BadTexts(problem) });
                        None
                    }
                    None => Some(record.texts.clone()),
                }
            }
        };
        roles.push(shipped.role(texts, entries.contains_key(shipped.id)));
    }
    for (id, entry) in entries.iter().filter(|(id, _)| built_in(id).is_none()) {
        match own_role(id, entry) {
            Ok(own) => roles.push(Role {
                id: id.clone(),
                texts: own.texts,
                repeatable: own.shape.repeatable,
                standing: own.shape.standing.into(),
                origin: Origin::Own,
                stored: true,
            }),
            Err(fault) => problems.push(Problem::Unreadable { id: id.clone(), fault }),
        }
    }
    Catalog { roles, problems }
}

/// A stable digest of what a catalog briefs teams with: every role's id,
/// texts, repeatability and standing, in order — never where a role came
/// from, which no brief says. The same roles give the same fingerprint in
/// every build, so one stored by an earlier launch still compares. On the
/// wire it is its digest; what comes back is read through [`Fingerprint::parse`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct Fingerprint(String);

impl Fingerprint {
    pub fn of(roles: &[Role]) -> Fingerprint {
        let mut digest = Sha256::new();
        // Each text is fed with its length before it, so no two catalogs
        // can feed the same bytes: "ab" + "c" is not "a" + "bc".
        let mut text = |text: &str| {
            digest.update((text.len() as u64).to_le_bytes());
            digest.update(text.as_bytes());
        };
        text(&roles.len().to_string());
        for role in roles {
            text(&role.id);
            text(&role.texts.label);
            text(&role.texts.summary);
            text(&role.texts.charter.len().to_string());
            for line in &role.texts.charter {
                text(line);
            }
            text(if role.repeatable { "repeatable" } else { "singleton" });
            text(match role.standing {
                Standing::Leads => "leads",
                Standing::Reports => "reports",
                Standing::Peer => "peer",
            });
        }
        Fingerprint(digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// A fingerprint as it was stored, or none for text that is not one.
    pub fn parse(text: &str) -> Option<Fingerprint> {
        let text = text.trim();
        let digest = text.len() == 64 && text.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        digest.then(|| Fingerprint(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::file::{read_entry, Record};
    use crate::domain::role::OwnStanding;

    const DOCS: &str = r#"{"label":"Docs","summary":"writes the docs","charter":["You WRITE."]}"#;

    fn entries(files: &[(&str, &str)]) -> BTreeMap<String, Entry> {
        files.iter().map(|(id, json)| (id.to_string(), read_entry(json.as_bytes()))).collect()
    }

    fn role<'a>(catalog: &'a Catalog, id: &str) -> &'a Role {
        catalog.roles.iter().find(|role| role.id == id).unwrap_or_else(|| panic!("no {id} in {:?}", catalog.roles))
    }

    fn unreadable(id: &str, fault: Fault) -> Problem {
        Problem::Unreadable { id: id.into(), fault }
    }

    #[test]
    fn no_files_is_the_built_ins_as_shipped() {
        let catalog = merge(&BTreeMap::new());
        let ids: Vec<&str> = catalog.roles.iter().map(|role| role.id.as_str()).collect();
        assert_eq!(ids, ["lead", "impl", "reviewer", "tester", "analyst", "peer"]);
        assert!(catalog.roles.iter().all(|role| role.origin == Origin::BuiltIn));
        assert_eq!(catalog.problems, []);
        assert_eq!(role(&catalog, "lead").standing, Standing::Leads);
        assert!(!role(&catalog, "lead").repeatable);
    }

    #[test]
    fn a_built_in_s_file_rewrites_its_texts_and_never_what_it_is() {
        let catalog = merge(&entries(&[("lead", r#"{"label":"Chief","summary":"runs it","charter":["You run it."],"repeatable":true,"standing":"peer"}"#)]));
        let lead = role(&catalog, "lead");
        assert_eq!((lead.texts.label.as_str(), lead.origin), ("Chief", Origin::Edited));
        assert_eq!((lead.repeatable, lead.standing), (false, Standing::Leads));
        assert_eq!(catalog.problems, [Problem::ShapeIgnored { id: "lead".into() }]);
    }

    #[test]
    fn a_built_in_s_file_that_briefs_nobody_keeps_the_shipped_texts_and_says_why() {
        let catalog = merge(&entries(&[("reviewer", r#"{"standing":"leads"}"#), ("tester", "not json")]));
        assert_eq!(role(&catalog, "reviewer").origin, Origin::BuiltIn);
        assert_eq!(role(&catalog, "reviewer").texts.label, "Reviewer");
        assert_eq!(role(&catalog, "tester").origin, Origin::BuiltIn);
        assert_eq!(
            catalog.problems,
            [
                Problem::ShapeIgnored { id: "reviewer".into() },
                Problem::BuiltInUnreadable { id: "reviewer".into(), fault: Fault::BadTexts(TextProblem::NoLabel) },
                Problem::BuiltInUnreadable { id: "tester".into(), fault: Fault::Unparsed(Unparsed::NotJson) },
            ]
        );
    }

    #[test]
    fn a_role_of_one_s_own_follows_the_built_ins_and_defaults_to_a_repeatable_working_role() {
        let catalog = merge(&entries(&[("zeta", DOCS), ("docs", DOCS)]));
        let ids: Vec<&str> = catalog.roles.iter().skip(BUILT_INS.len()).map(|role| role.id.as_str()).collect();
        assert_eq!(ids, ["docs", "zeta"]);
        let docs = role(&catalog, "docs");
        assert_eq!((docs.origin, docs.repeatable, docs.standing), (Origin::Own, true, Standing::Reports));
    }

    #[test]
    fn a_role_of_one_s_own_takes_the_shape_its_file_gives() {
        let catalog = merge(&entries(&[("pair", r#"{"label":"Pair","summary":"pairs","charter":["You PAIR."],"repeatable":false,"standing":"peer"}"#)]));
        let pair = role(&catalog, "pair");
        assert_eq!((pair.repeatable, pair.standing), (false, Standing::Peer));
    }

    #[test]
    fn a_file_of_one_s_own_that_briefs_nobody_is_left_out_and_says_why() {
        let catalog = merge(&entries(&[
            ("Docs", DOCS),
            ("blob", "[1]"),
            ("flag", r#"{"label":"F","summary":"s","charter":["c"],"repeatable":"yes"}"#),
            ("boss", r#"{"label":"B","summary":"s","charter":["c"],"standing":"leads"}"#),
            ("mute", r#"{"label":"M","summary":"s","charter":[]}"#),
        ]));
        assert_eq!(catalog.roles.len(), BUILT_INS.len(), "{:?}", catalog.roles);
        assert_eq!(
            catalog.problems,
            [
                unreadable("Docs", Fault::BadId(IdProblem::NotAnAddress)),
                unreadable("blob", Fault::Unparsed(Unparsed::NotObject)),
                unreadable("boss", Fault::BadStanding),
                unreadable("flag", Fault::BadRepeatable),
                unreadable("mute", Fault::BadTexts(TextProblem::BlankCharter)),
            ]
        );
    }

    #[test]
    fn an_own_role_is_judged_by_its_name_before_its_bytes() {
        assert_eq!(own_role("impl-2", &read_entry(b"not json")), Err(Fault::BadId(IdProblem::NumberedTail)));
        let record = Entry::Record(Record { texts: read_texts(), repeatable: Field::Absent, standing: Field::Valid(OwnStanding::Peer) });
        assert_eq!(own_role("docs", &record), Ok(OwnRole { texts: read_texts(), shape: Shape { repeatable: true, standing: OwnStanding::Peer } }));
    }

    fn read_texts() -> RoleTexts {
        RoleTexts { label: "Docs".into(), summary: "writes the docs".into(), charter: vec!["You WRITE.".into()] }
    }

    #[test]
    fn the_fingerprint_is_the_same_for_the_same_briefs_wherever_they_came_from() {
        let shipped = merge(&BTreeMap::new());
        let lead = &BUILT_INS[0];
        let same_texts = format!(r#"{{"label":"{}","summary":"{}","charter":{:?}}}"#, lead.label, lead.summary, lead.charter);
        let edited_back = merge(&entries(&[("lead", &same_texts)]));
        assert_eq!(role(&edited_back, "lead").origin, Origin::Edited);
        assert_eq!(Fingerprint::of(&shipped.roles), Fingerprint::of(&edited_back.roles));
    }

    #[test]
    fn the_fingerprint_changes_with_anything_a_brief_says() {
        let base = merge(&entries(&[("docs", DOCS)])).roles;
        let changed = |change: fn(&mut Role)| {
            let mut roles = base.clone();
            change(roles.last_mut().unwrap());
            Fingerprint::of(&roles)
        };
        let before = Fingerprint::of(&base);
        assert_ne!(changed(|role| role.id = "doc".into()), before);
        assert_ne!(changed(|role| role.texts.label = "Doc".into()), before);
        assert_ne!(changed(|role| role.texts.summary = "writes".into()), before);
        assert_ne!(changed(|role| role.texts.charter.push("More.".into())), before);
        assert_ne!(changed(|role| role.repeatable = false), before);
        assert_ne!(changed(|role| role.standing = Standing::Peer), before);
        assert_ne!(Fingerprint::of(&base[..base.len() - 1]), before, "a role fewer");
    }

    #[test]
    fn texts_split_differently_are_other_briefs() {
        let mut one = merge(&BTreeMap::new()).roles;
        let mut two = one.clone();
        one[0].texts.charter = vec!["ab".into(), "c".into()];
        two[0].texts.charter = vec!["a".into(), "bc".into()];
        assert_ne!(Fingerprint::of(&one), Fingerprint::of(&two));
    }

    /// The digest itself, pinned: a change to what is fed, or in what order,
    /// changes every stored fingerprint and briefs every team once more — so
    /// it is a change made on purpose, here, or not at all.
    #[test]
    fn the_shipped_catalog_has_the_fingerprint_it_had() {
        let shipped = Fingerprint::of(&merge(&BTreeMap::new()).roles);
        assert_eq!(shipped.as_str(), "0319b04e25dd6236f50ddca4643d5a664b1c2edc43b032b97aef6776a33cc777");
    }

    #[test]
    fn a_stored_fingerprint_reads_back_and_anything_else_is_none() {
        let fingerprint = Fingerprint::of(&merge(&BTreeMap::new()).roles);
        assert_eq!(fingerprint.as_str().len(), 64);
        assert_eq!(Fingerprint::parse(&format!("{}\n", fingerprint.as_str())), Some(fingerprint.clone()));
        assert_eq!(Fingerprint::parse(&fingerprint.as_str().to_uppercase()), None);
        assert_eq!(Fingerprint::parse(&fingerprint.as_str()[1..]), None);
        assert_eq!(Fingerprint::parse("[{\"id\":\"lead\"}]"), None, "the old page's stored form");
    }
}
