//! What a role IS, as opposed to what it is called.
//!
//! A role carries a charter: what its holder does, and what it does not. The
//! holder is told its own; everyone else is told the one-line summary, so a
//! teammate knows what may be asked of whom. The rules read a role's
//! standing and its grants, never its id — that is what lets a catalog hold
//! roles the built-ins never heard of.
//!
//! Standing and grants are independent: standing is where a role stands in
//! its team, grants are what its holder may do. A role of the person's own
//! takes any grants with any standing.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A power a role grants its holder. Each is protection: a door that needs
/// one refuses a holder whose role does not grant it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub enum Capability {
    /// Hands out work: a mail of kind `task` is a work order from it.
    AssignWork,
    /// Changes the roles its own team's members hold.
    ManageRoster,
    /// Makes roles of the catalog.
    CreateRoles,
    /// Starts agents, and controls those of its own team: stops, restarts,
    /// closes them, types into their panes, disbands the team. Files written
    /// while it only started agents call it `spawnAgents`.
    #[serde(alias = "spawnAgents")]
    ManageAgents,
    /// Runs the team's board: assigns, reprioritises, accepts, cancels.
    ManageBoard,
}

/// The powers a role grants — none, some or all, in any combination.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct Grants(BTreeSet<Capability>);

impl Grants {
    /// No power at all: what a role grants when nothing says it grants any.
    pub const NONE: Grants = Grants(BTreeSet::new());

    pub fn may(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }

    /// That these grant `power` — or the refusal naming it.
    pub fn require(&self, power: Capability) -> Result<(), PowerRefusal> {
        if self.may(power) {
            Ok(())
        } else {
            Err(PowerRefusal::MayNot { power })
        }
    }

    /// That `handed` are no more than these — the one bound on what a
    /// holder hands on: an agent grants no more than it holds — or the
    /// refusal naming what is beyond them, so the asker knows what to drop.
    pub fn hand_on(&self, handed: &Grants) -> Result<(), PowerRefusal> {
        let excess: Grants = handed.0.difference(&self.0).copied().collect();
        if excess.0.is_empty() {
            Ok(())
        } else {
            Err(PowerRefusal::BeyondOwn { excess })
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.0.iter().copied()
    }
}

/// Why a holder may not do what it asked, by the powers its role grants:
/// one it does not grant, or ones it would hand on beyond its own. The one
/// answer every judge that bounds a holder by its powers gives — making a
/// role, starting an agent, changing a member's role.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum PowerRefusal {
    /// The holder's role does not grant `power`.
    MayNot { power: Capability },
    /// What was asked would grant `excess`, which the holder's own role
    /// does not.
    BeyondOwn { excess: Grants },
}

impl FromIterator<Capability> for Grants {
    fn from_iter<I: IntoIterator<Item = Capability>>(capabilities: I) -> Grants {
        Grants(capabilities.into_iter().collect())
    }
}

/// Where a role stands in its team's hierarchy — the one property the rules
/// read. A team's shape is judged by how many members lead it, and a `task`
/// is taken only from one that does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "roles/")]
pub enum Standing {
    /// Answers for the team and hands out the work; a team holds at most one.
    Leads,
    /// Works under a lead, so it cannot stand on a team that has none.
    Reports,
    /// An equal among equals: nobody assigns, nobody outranks. Stands only
    /// with other peers — a flat team.
    Peer,
}

/// Where a pseudonym of the user's own may stand: under a lead, or as a
/// peer. A role of one's own that leads implements the head's pseudonym —
/// the head's address is always [`crate::domain::roster::HEAD`] — and so
/// never declares one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "roles/")]
pub enum DeclaredStanding {
    Reports,
    Peer,
}

impl From<DeclaredStanding> for Standing {
    fn from(standing: DeclaredStanding) -> Standing {
        match standing {
            DeclaredStanding::Reports => Standing::Reports,
            DeclaredStanding::Peer => Standing::Peer,
        }
    }
}

/// Where a role of the user's own seats its holders — its pseudonym, fixed
/// when the role is made. A pseudonym is the address its holders sit at,
/// where it stands and whether its holders are numbered.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Place {
    /// At a built-in's pseudonym — `deep-reviewer` at `reviewer-N`, `chief`
    /// at the head's place — standing and numbered as that one is.
    Implements { pseudonym: String },
    /// At a pseudonym of its own, its id, standing and numbered as said.
    Declares { standing: DeclaredStanding, repeatable: bool },
}

/// What a role says: how a person picks it, the line every other member is
/// told, and the charter its holder is told — one paragraph per entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct RoleTexts {
    pub label: String,
    pub summary: String,
    /// The whole charter: its core, then its details.
    pub charter: Vec<String>,
    /// How many of the charter's first paragraphs are its core; the rest
    /// are its details. Never more than the charter has.
    pub core_lines: usize,
}

impl RoleTexts {
    /// The texts as a person types them: the charter's core and its details
    /// each one text, a paragraph per line, its blank lines no paragraph —
    /// the one split every door shares.
    pub fn typed(label: &str, summary: &str, core: &str, details: &str) -> RoleTexts {
        let paragraphs = |text: &str| -> Vec<String> { text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).collect() };
        let core = paragraphs(core);
        let core_lines = core.len();
        RoleTexts { label: label.to_string(), summary: summary.to_string(), charter: [core, paragraphs(details)].concat(), core_lines }
    }

    /// The texts with the whitespace around each one gone — how a file is
    /// read and how a write is taken, so the two cannot differ by a space.
    pub fn tidied(&self) -> RoleTexts {
        RoleTexts {
            label: self.label.trim().to_string(),
            summary: self.summary.trim().to_string(),
            charter: self.charter.iter().map(|line| line.trim().to_string()).collect(),
            core_lines: self.core_lines,
        }
    }
}

/// What a role of the user's own is, beside what it says: where its holders
/// sit, and what they may do.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct Shape {
    pub place: Place,
    pub grants: Grants,
}

impl Shape {
    /// Where a pseudonym of one's own stands when a file says nothing: under
    /// a lead.
    pub const DEFAULT_STANDING: DeclaredStanding = DeclaredStanding::Reports;
    /// Whether it numbers its holders when a file says nothing: it does.
    pub const DEFAULT_REPEATABLE: bool = true;
    /// A role file that says none of it: a repeatable working role of its
    /// own pseudonym, the commonest kind, with no power — what a file
    /// written before grants were reads as.
    pub const DEFAULT: Shape = Shape { place: Place::Declares { standing: Shape::DEFAULT_STANDING, repeatable: Shape::DEFAULT_REPEATABLE }, grants: Grants::NONE };
}

/// Where a role of the catalog comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub enum Origin {
    /// A built-in, as KeepDeck ships it.
    BuiltIn,
    /// A built-in whose texts a role file rewrites.
    Edited,
    /// A role of the user's own.
    Own,
}

/// One role a team member can hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct Role {
    /// The catalog's key, never moved once the role is made.
    pub id: String,
    /// The pseudonym its holders sit at: the address teammates type,
    /// numbered when it numbers its holders (`impl-1`) and alone when it
    /// does not (`architect`, the head's [`crate::domain::roster::HEAD`]).
    /// Its own id for a role that declares it, a built-in's for one that
    /// implements it (`deep-reviewer` at `reviewer-N`).
    pub pseudonym: String,
    #[serde(flatten)]
    #[ts(flatten)]
    pub texts: RoleTexts,
    /// Whether its pseudonym numbers its holders, and where it stands: the
    /// pseudonym's, whichever role holds it.
    pub repeatable: bool,
    pub standing: Standing,
    pub grants: Grants,
    pub origin: Origin,
    /// A file stands under the id — one of the user's own always, a built-in
    /// when a file edits it, or would and briefs nobody: what a removal
    /// there takes away.
    pub stored: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grants(capabilities: &[Capability]) -> Grants {
        capabilities.iter().copied().collect()
    }

    #[test]
    fn grants_hold_what_they_name_and_nothing_else() {
        let some = grants(&[Capability::ManageAgents, Capability::ManageBoard]);
        assert!(some.may(Capability::ManageAgents) && some.may(Capability::ManageBoard));
        assert!(!some.may(Capability::AssignWork));
        assert!(!Grants::NONE.may(Capability::CreateRoles));
    }

    #[test]
    fn grants_cover_no_more_than_they_hold() {
        let some = grants(&[Capability::ManageAgents, Capability::ManageBoard]);
        assert_eq!(some.hand_on(&grants(&[Capability::ManageBoard])), Ok(()));
        assert_eq!(some.hand_on(&some), Ok(()));
        assert_eq!(some.hand_on(&Grants::NONE), Ok(()));
        // What is beyond is named, and only that: what to drop.
        assert_eq!(
            some.hand_on(&grants(&[Capability::ManageBoard, Capability::ManageRoster])),
            Err(PowerRefusal::BeyondOwn { excess: grants(&[Capability::ManageRoster]) }),
            "one more than held"
        );
        assert_eq!(Grants::NONE.hand_on(&grants(&[Capability::ManageBoard])), Err(PowerRefusal::BeyondOwn { excess: grants(&[Capability::ManageBoard]) }));
    }

    #[test]
    fn a_power_not_granted_is_refused_by_its_name() {
        let some = grants(&[Capability::ManageAgents]);
        assert_eq!(some.require(Capability::ManageAgents), Ok(()));
        assert_eq!(some.require(Capability::ManageRoster), Err(PowerRefusal::MayNot { power: Capability::ManageRoster }));
        assert_eq!(
            serde_json::to_value(PowerRefusal::BeyondOwn { excess: grants(&[Capability::ManageBoard]) }).unwrap(),
            serde_json::json!({ "kind": "beyondOwn", "excess": ["manageBoard"] })
        );
    }

    #[test]
    fn grants_cross_as_a_list_of_their_names() {
        let some = grants(&[Capability::ManageBoard, Capability::AssignWork]);
        assert_eq!(serde_json::to_string(&some).unwrap(), r#"["assignWork","manageBoard"]"#);
        let read: Grants = serde_json::from_str(r#"["manageRoster","createRoles","manageAgents","manageBoard","assignWork"]"#).unwrap();
        assert_eq!(read.iter().count(), 5);
        assert!(serde_json::from_str::<Grants>(r#"["leads"]"#).is_err(), "no power of another name");
    }

    #[test]
    fn a_typed_charter_is_one_paragraph_per_line_and_no_blank_ones() {
        let typed = RoleTexts::typed("Docs", "writes", "", "  You WRITE. \n\n\t\nYou do not ship.\r\n");
        assert_eq!((typed.charter, typed.core_lines), (vec!["You WRITE.".to_string(), "You do not ship.".to_string()], 0));
        assert_eq!(RoleTexts::typed("Docs", "writes", " \n ", "\n").charter, Vec::<String>::new());
    }

    #[test]
    fn a_typed_core_stands_first_and_is_counted_without_its_blank_lines() {
        let both = RoleTexts::typed("Docs", "writes", "\nYou WRITE.\n\n Ask first. \n", "\nYou do not ship.");
        assert_eq!((both.charter, both.core_lines), (vec!["You WRITE.".to_string(), "Ask first.".to_string(), "You do not ship.".to_string()], 2));
        let core_alone = RoleTexts::typed("Docs", "writes", "You WRITE.", " ");
        assert_eq!((core_alone.charter, core_alone.core_lines), (vec!["You WRITE.".to_string()], 1));
    }
}
