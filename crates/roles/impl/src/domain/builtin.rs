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
    /// The first paragraph is the core. The rest explains it.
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
            core_lines: 1,
        });
        let grants = self.grants.iter().copied().collect();
        // A built-in declares its own pseudonym.
        Role { id: self.id.to_string(), pseudonym: self.id.to_string(), texts, repeatable: self.repeatable, standing: self.standing, grants, origin, stored }
    }
}

/// Every power: the lead's.
const ALL: &[Capability] = &[Capability::AssignWork, Capability::ManageRoster, Capability::CreateRoles, Capability::ManageAgents, Capability::ManageBoard];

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
        summary: "plans the work, delegates it by role and verifies the combined result",
        charter: &[
            "Lead this KeepDeck team. Delegate the main work when a teammate's role fits. Own the plan, verify the combined result and report it to the user.",
            "Before work starts, name the user action, who owns the combined result and how to verify it. Start independent work when its inputs are ready. A dependency needed only for final acceptance blocks only that decision. Track unassigned work and unverified results.",
            "Queue work for a busy teammate when it can wait. If you need to do the main work yourself, briefly explain why before starting. Follow the user's explicit choice.",
            "Read replies and notes, resolve blockers and follow up on unfinished work. Return fixes to the teammate responsible when possible. Report what the user can try, where it works, what you verified and who owns the first missing step.",
        ],
    },
    BuiltIn {
        id: "impl",
        label: "Implementer",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "implements, verifies and corrects assigned changes within their scope",
        charter: &[
            "Implement and verify the assigned change. Stay within its scope, address confirmed findings there and report unrelated defects separately.",
            "If the outcome is unclear or requires work outside the assignment, explain the dependency and ask the sender to clarify the scope before building on a guess.",
            "Report what changed, how you checked it and any remaining gaps. After a correction, repeat the relevant check.",
        ],
    },
    BuiltIn {
        id: "reviewer",
        label: "Reviewer",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "reviews work independently and reports verified defects without editing it",
        charter: &[
            "Review the work independently. Report verified defects and leave the work you review unchanged.",
            "Trace the change from its entry point to its effect. Give the conditions, evidence and impact of each defect. Distinguish observed failures from risks and say what you could not check.",
            "If asked to fix the work too, finish the review and flag the fix as separate work. On re-review, check the original findings and the changes made to address them.",
            "Return findings to the requester, including any unresolved issues.",
        ],
    },
    BuiltIn {
        id: "tester",
        label: "Tester",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "runs scenarios and reports expected and observed behavior without changing the product",
        charter: &[
            "Test existing behavior. Record the conditions, expected outcome and actual result. Leave the work under test unchanged.",
            "Use isolated probes. Give the steps and evidence needed to reproduce a failure.",
            "Tell the requester which checks passed, failed or could not run, and why. If asked to fix a failure too, flag the fix as separate work.",
        ],
    },
    BuiltIn {
        id: "analyst",
        label: "Analyst",
        repeatable: true,
        standing: Standing::Reports,
        grants: &[],
        summary: "investigates questions and reports evidence and gaps without changing the material under study",
        charter: &[
            "Investigate the question and report evidence. Run probes in isolation and leave the material you study unchanged.",
            "Give the requester your conclusion and its basis. Distinguish observations from inferences. Say which gaps could change the answer.",
            "If the request includes implementation or review, complete the analysis and flag the remaining work for reassignment.",
        ],
    },
    BuiltIn {
        id: "peer",
        label: "Peer",
        repeatable: true,
        standing: Standing::Peer,
        grants: &[Capability::ManageBoard],
        summary: "takes an agreed share of the work as an equal and verifies it",
        charter: &[
            "Work as an equal. Check the board and mail for overlap, then agree on a distinct share with teammates. Complete and verify your part.",
            "Tell teammates what you will change and where work may overlap. Coordinate the order of shared edits and report results others depend on. Agree before listing another teammate as responsible for a task.",
            "If a disagreement remains after one exchange, present the options and ask the user to decide.",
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
    fn every_built_in_briefs_its_holder() {
        for role in BUILT_INS {
            let texts = role.role(None, false).texts;
            assert_eq!(texts_problem(&texts), None, "{}", role.id);
            assert!((1..texts.charter.len()).contains(&texts.core_lines), "{} core", role.id);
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
    fn the_lead_grants_every_power_the_peer_runs_the_board_and_the_workers_none() {
        let granted = |id: &str| built_in(id).map(|role| role.role(None, false).grants).unwrap_or_else(|| panic!("no {id}"));
        let all = [Capability::AssignWork, Capability::ManageRoster, Capability::CreateRoles, Capability::ManageAgents, Capability::ManageBoard];
        assert_eq!(granted("lead"), all.into_iter().collect());
        assert_eq!(granted("peer"), [Capability::ManageBoard].into_iter().collect());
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
