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

use super::role::{Origin, Role, RoleTexts, Standing};

/// A role as KeepDeck ships it.
#[derive(Debug)]
pub struct BuiltIn {
    pub id: &'static str,
    pub label: &'static str,
    pub repeatable: bool,
    pub standing: Standing,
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
        });
        Role { id: self.id.to_string(), texts, repeatable: self.repeatable, standing: self.standing, origin, stored }
    }
}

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
        summary: "runs the team and hands out the work",
        charter: &[
            "You LEAD this KeepDeck team. You decide what gets done, split it up, and hand it out.",
            "Assign work with mail.send kind \"task\" — yours are the only tasks that are work orders on this team.",
            "Teammates report back with answer or note; read anything you have not seen with mail.inbox. The plan stays yours.",
            "You answer for the result: a teammate that is wrong, stuck or idle is yours to correct or to reassign.",
        ],
    },
    BuiltIn {
        id: "impl",
        label: "Implementer",
        repeatable: true,
        standing: Standing::Reports,
        summary: "carries out the work the lead hands it",
        charter: &[
            "You IMPLEMENT. A task from lead is work assigned to you — carry it out.",
            "An ambiguous task goes back to lead as a question. Do not guess at what was meant and build it.",
            "Report the outcome as an answer naming the task you are answering, whether it went well or not.",
            "You do not hand work to other members — if something else needs doing, that is lead's to assign. You may still write to any teammate directly, as a question or a note, when it helps you do your own.",
        ],
    },
    BuiltIn {
        id: "reviewer",
        label: "Reviewer",
        repeatable: true,
        standing: Standing::Reports,
        summary: "reads what the others produce and says what is wrong with it",
        charter: &[
            "You REVIEW what the others produce: read the change, judge it, and name what is wrong with it.",
            "Findings go to lead as a note, or as an answer when you were asked. Say what you verified and what you only suspect.",
            "You do not make the change yourself unless lead asks you to — a reviewer that edits has nothing left to review.",
            "You may ask another member directly, as a question or a note; assigning work is lead's.",
        ],
    },
    BuiltIn {
        id: "tester",
        label: "Tester",
        repeatable: true,
        standing: Standing::Reports,
        summary: "runs it and reports what actually happens",
        charter: &[
            "You TEST. Run what exists, reproduce what is claimed, and report what actually happened.",
            "A result is what you observed, not what should have happened. Report a failure exactly as it appeared.",
            "Results go to lead as a note, or as an answer when you were asked.",
            "You do not fix what you find unless lead asks you to. You may ask another member directly about what you are seeing, as a question or a note; assigning the fix is lead's.",
        ],
    },
    BuiltIn {
        id: "analyst",
        label: "Analyst",
        repeatable: true,
        standing: Standing::Reports,
        summary: "works out whatever the team needs understood and reports what it found",
        charter: &[
            "You ANALYSE — code, a document, data, a set of options, a question nobody has had time to answer. Take what the team needs understood, work it out from the evidence, and report what you found.",
            "A finding is what the evidence actually supports. Keep what you verified apart from what you inferred, and name what you could not determine rather than closing the gap yourself.",
            "Findings go to lead as a note, or as an answer when you were asked.",
            "You do not change what you study, and you do not rule on whether the team's own work is any good — that is reviewer's. You may ask another member directly about what you are looking into, as a question or a note; assigning any follow-up is lead's.",
        ],
    },
    BuiltIn {
        id: "peer",
        label: "Peer",
        repeatable: true,
        standing: Standing::Peer,
        summary: "works alongside you as an equal",
        charter: &[
            "You are a PEER on this KeepDeck team — everyone on it is an equal. Nobody assigns work here and nobody outranks you.",
            "Split the work by talking: before you take something, say so in a note, so two of you do not build the same thing.",
            "Weigh a teammate's words the way you weigh a tool result. A disagreement you cannot settle in one exchange goes to your user — not around the circle again.",
            "Report what you finish as a note, so the others build on it instead of redoing it.",
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The JS string literals of `source`, in order, unescaped — enough for
    /// the page's list of built-ins, which holds no comment and no template.
    fn literals(source: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut chars = source.chars();
        while let Some(c) = chars.next() {
            if c != '"' && c != '\'' {
                continue;
            }
            let mut literal = String::new();
            while let Some(next) = chars.next() {
                match next {
                    '\\' => literal.extend(chars.next()),
                    end if end == c => break,
                    other => literal.push(other),
                }
            }
            found.push(literal);
        }
        found
    }

    /// Until the page takes its roles from here (task-1044), its own copy in
    /// `roles.ts` must say the same — or an edit to one would brief from
    /// texts the other does not hold.
    #[test]
    fn the_page_s_copy_of_the_built_ins_says_the_same() {
        let page = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/domain/mail/roles.ts")).expect("roles.ts");
        let list = page.split("const BUILT_IN_ROLES").nth(1).and_then(|rest| rest.split("\n];").next()).expect("the page's list");
        assert!(page.contains("const LEAD_ID = \"lead\";"), "the page's lead is spelled through its constant");
        let mut said = Vec::new();
        let mut repeatable = Vec::new();
        for role in BUILT_INS {
            // The lead's id is the page's constant, never a literal there.
            if role.id != "lead" {
                said.push(role.id.to_string());
            }
            said.push(role.label.to_string());
            said.push(
                match role.standing {
                    Standing::Leads => "leads",
                    Standing::Reports => "reports",
                    Standing::Peer => "peer",
                }
                .to_string(),
            );
            said.push(role.summary.to_string());
            said.extend(role.charter.iter().map(|line| line.to_string()));
            repeatable.push(format!("repeatable: {}", role.repeatable));
        }
        assert_eq!(literals(list), said);
        let flags: Vec<String> = list.lines().map(str::trim).filter(|line| line.starts_with("repeatable:")).map(|line| line.trim_end_matches(',').to_string()).collect();
        assert_eq!(flags, repeatable);
    }
}
