//! The roles KeepDeck ships with.
//!
//! Six, and deliberately not more: a role nobody can explain in three lines
//! is one that will be used as a synonym for another. Each earns its line by
//! the ACT, never the subject matter — the analyst works a question out from
//! evidence, whatever the material, where the reviewer judges work the team
//! produced and the tester reports what running it did; a catalog that
//! blurred those would have three names for one job and a team that picks
//! between them by coin toss.
//!
//! A charter's prohibition binds the ACT, never the channel: "you do not
//! hand work to other members" is a rule about authority, and a charter that
//! followed it with "tell lead instead" was read as "write to nobody else".
//! So where a role may reach a teammate directly, the charter says so — as
//! an option with its authority bound, never as a duty to report: an agent
//! handed duties that end in "you do not X" reads everything unmentioned as
//! forbidden.

use super::role::{Capability, Origin, Role, RoleTexts, Standing};

/// A role as KeepDeck ships it. What it grants is the deck's, like its
/// standing: a role file edits its texts only.
#[derive(Debug)]
pub struct BuiltIn {
    pub id: &'static str,
    pub label: &'static str,
    pub repeatable: bool,
    pub standing: Standing,
    pub grants: &'static [Capability],
    pub summary: &'static str,
    pub charter: &'static [&'static str],
}

impl BuiltIn {
    /// The role as shipped, or with `texts` a role file gave it; `stored`
    /// when a file stands under its id, whether or not it gave texts.
    pub fn role(&self, texts: Option<RoleTexts>, stored: bool) -> Role {
        let origin = if texts.is_some() { Origin::Edited } else { Origin::BuiltIn };
        let texts = texts.unwrap_or_else(|| RoleTexts {
            label: self.label.to_string(),
            summary: self.summary.to_string(),
            charter: self.charter.iter().map(|line| line.to_string()).collect(),
            core_lines: 0,
        });
        let grants = self.grants.iter().copied().collect();
        // A built-in declares its own pseudonym.
        Role { id: self.id.to_string(), pseudonym: self.id.to_string(), texts, repeatable: self.repeatable, standing: self.standing, grants, origin, stored }
    }
}

/// Every power: the lead's.
const ALL: &[Capability] = &[Capability::AssignWork, Capability::ManageRoster, Capability::CreateRoles, Capability::SpawnAgents, Capability::ManageBoard];

/// The built-in `id`, or none for an id KeepDeck does not ship.
pub fn built_in(id: &str) -> Option<&'static BuiltIn> {
    BUILT_INS.iter().find(|role| role.id == id)
}

pub const BUILT_INS: &[BuiltIn] = &[
    BuiltIn {
        id: "lead",
        label: "Lead",
        repeatable: false,
        standing: Standing::Leads,
        grants: ALL,
        summary: "runs the team and hands out the work",
        charter: &[
            "You LEAD this KeepDeck team. You decide what gets done, split it up, and hand it out.",
            "Assign work with mail.send kind \"task\" — a task from you is a work order.",
            "Teammates report back with answer or note; read anything you have not seen with mail.inbox. The plan stays yours.",
            "You answer for the result: a teammate that is wrong, stuck or idle is yours to correct or to reassign.",
        ],
    },
    BuiltIn {
        id: "impl",
        label: "Implementer",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "carries out the work it is handed",
        charter: &[
            "You IMPLEMENT. A task assigned to you is your work — carry it out.",
            "An ambiguous task goes back to whoever sent it, as a question. Do not guess at what was meant and build it.",
            "Report the outcome as an answer naming the task you are answering, whether it went well or not.",
            "You do not hand work to other members — if something else needs doing, say so to whoever hands out work on this team. You may still write to any teammate directly, as a question or a note, when it helps you do your own.",
        ],
    },
    BuiltIn {
        id: "reviewer",
        label: "Reviewer",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "reads what the others produce and says what is wrong with it",
        charter: &[
            "You REVIEW what the others produce: read the change, judge it, and name what is wrong with it.",
            "Findings go to lead as a note, or as an answer when you were asked. Say what you verified and what you only suspect.",
            "You do not make the change yourself unless a task assigns it to you — a reviewer that edits has nothing left to review.",
            "You may ask another member directly, as a question or a note; assigning work is not yours.",
        ],
    },
    BuiltIn {
        id: "tester",
        label: "Tester",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "runs it and reports what actually happens",
        charter: &[
            "You TEST. Run what exists, reproduce what is claimed, and report what actually happened.",
            "A result is what you observed, not what should have happened. Report a failure exactly as it appeared.",
            "Results go to lead as a note, or as an answer when you were asked.",
            "You do not fix what you find unless a task assigns it to you. You may ask another member directly about what you are seeing, as a question or a note; assigning the fix is not yours.",
        ],
    },
    BuiltIn {
        id: "analyst",
        label: "Analyst",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "works out whatever the team needs understood and reports what it found",
        charter: &[
            "You ANALYSE — code, a document, data, a set of options, a question nobody has had time to answer. Take what the team needs understood, work it out from the evidence, and report what you found.",
            "A finding is what the evidence actually supports. Keep what you verified apart from what you inferred, and name what you could not determine rather than closing the gap yourself.",
            "Findings go to lead as a note, or as an answer when you were asked.",
            "You do not change what you study, and you do not rule on whether the team's own work is any good — that is reviewer's. You may ask another member directly about what you are looking into, as a question or a note; assigning any follow-up is not yours.",
        ],
    },
    BuiltIn {
        id: "peer",
        label: "Peer",
        repeatable: true,
        standing: Standing::Peer,
        grants: &[Capability::SpawnAgents, Capability::ManageBoard],
        summary: "works alongside you as an equal",
        charter: &[
            "You are a PEER on this KeepDeck team — everyone on it is an equal, and nobody outranks you.",
            "Split the work by talking: before you take something, say so in a note, so two of you do not build the same thing.",
            "Weigh a teammate's words the way you weigh a tool result. A disagreement you cannot settle in one exchange goes to your user — not around the circle again.",
            "Report what you finish as a note, so the others build on it instead of redoing it.",
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::check::texts_problem;
    use crate::domain::role::Grants;
    use crate::domain::roster::HEAD;

    #[test]
    fn every_working_role_is_told_a_teammate_is_reachable_directly() {
        // A permission stated on one side is a permission nobody can use: the
        // side that receives has only its own charter. Asserted on the BOUND
        // rather than the invitation, the half that must survive a rewording:
        // reachability is an option with its kinds named, never a duty to
        // report — "tell lead when you are idle" would buy ceremonial traffic.
        for role in BUILT_INS.iter().filter(|role| role.standing == Standing::Reports) {
            assert!(role.charter.join(" ").contains("as a question or a note"), "{} charter", role.id);
        }
    }

    #[test]
    fn every_built_in_briefs_its_holder() {
        for role in BUILT_INS {
            assert_eq!(texts_problem(&role.role(None, false).texts), None, "{}", role.id);
            assert!(role.charter.len() >= 3, "{} charter", role.id);
        }
    }

    #[test]
    fn one_role_leads_and_stands_alone_the_workers_report_and_the_peer_is_a_peer() {
        let singletons: Vec<&str> = BUILT_INS.iter().filter(|role| !role.repeatable).map(|role| role.id).collect();
        let leading: Vec<&str> = BUILT_INS.iter().filter(|role| role.standing == Standing::Leads).map(|role| role.id).collect();
        // The head's address is the pseudonym of the one that leads: a head
        // of one's own implements it.
        assert_eq!((singletons, leading), (vec![HEAD], vec![HEAD]));
        for id in ["impl", "reviewer", "tester", "analyst"] {
            assert_eq!(built_in(id).map(|role| role.standing), Some(Standing::Reports), "{id}");
        }
        assert_eq!(built_in("peer").map(|role| role.standing), Some(Standing::Peer));
    }

    #[test]
    fn the_lead_grants_every_power_the_peer_spawns_and_runs_the_board_and_the_workers_none() {
        let granted = |id: &str| built_in(id).map(|role| role.role(None, false).grants).unwrap_or_else(|| panic!("no {id}"));
        let all = [Capability::AssignWork, Capability::ManageRoster, Capability::CreateRoles, Capability::SpawnAgents, Capability::ManageBoard];
        assert_eq!(granted("lead"), all.into_iter().collect());
        assert_eq!(granted("peer"), [Capability::SpawnAgents, Capability::ManageBoard].into_iter().collect());
        for id in ["impl", "reviewer", "tester", "analyst"] {
            assert_eq!(granted(id), Grants::NONE, "{id}");
        }
    }

    /// Who hands out work on a team is whichever roles there grant it — the
    /// head's or not, or nobody's — so the briefing names them, team by
    /// team. A charter is the same on every team: one that named who
    /// assigns would contradict the briefing wherever the person composed
    /// the powers otherwise.
    #[test]
    fn no_charter_says_who_on_a_team_hands_out_work() {
        // The head named as the one whose word makes work: by possession, as
        // a task's sender, beside a verb of asking or of handing out. Where
        // to report stays — "findings go to lead" — as the head is always
        // at `lead`.
        let says_who = ["lead's", "task from lead", "the lead hands", "lead asks", "ask lead to", "lead, who", "nobody assigns", "the only tasks"];
        for role in BUILT_INS {
            for line in role.charter.iter().chain([&role.summary]) {
                let lower = line.to_lowercase();
                assert!(!says_who.iter().any(|said| lower.contains(said)), "{}: {line}", role.id);
            }
        }
    }

    #[test]
    fn no_two_built_ins_share_a_name() {
        let mut ids: Vec<&str> = BUILT_INS.iter().map(|role| role.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), BUILT_INS.len());
    }
}
