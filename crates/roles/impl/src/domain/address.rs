//! A mail address, and who one names on the deck.
//!
//! An address is a SEAT, and nothing else. A teammate on the sender's own
//! team is named by the address it holds — `impl-1`; a member of any team,
//! in any workspace, by that address and its team's id — `impl-1@team-3f9a`.
//! The id is the one name unique across the deck and untouched by a rename,
//! so it is the only team half read: a team's name can be changed, or
//! chosen to look like another team's id, and a pane's title is set by the
//! terminal — by the agent in it — so none of them names who gets a letter.
//!
//! Formatting and parsing sit together, so the address a sender is SHOWN is
//! one the resolve READS: the role half never holds an `@` (an id is
//! `[a-z][a-z0-9-]*`), so the split is at the first one.
//!
//! The deck reaches here as facts — the seats its panes hold, team by team,
//! workspace by workspace — and an answer is a code and its data, never a
//! sentence: the page words it. No catalog is read: an address is compared
//! as it is held, trimmed and in lowercase.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::roster::{blank, typed, Seat};

/// The deck as a resolve reads it: each workspace's teams, by id, and the
/// seats their members hold.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct AddressBook {
    pub workspaces: Vec<Bench>,
}

/// One workspace's teams and the members who sit on them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct Bench {
    pub id: String,
    pub teams: Vec<String>,
    pub members: Vec<Member>,
}

/// A member: its pane, its team and the seat it holds there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct Member {
    pub pane: String,
    pub team: String,
    pub seat: Seat,
}

/// Who sends: its pane, its team, and the workspace that team runs in.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct Sender {
    pub pane: String,
    pub team: String,
    pub workspace: String,
}

/// How far an address may reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub enum Reach {
    /// The sender's own workspace: a member a door acts on there, never one
    /// of another workspace.
    Workspace,
    /// The whole deck, across workspaces by a team's id: a letter.
    Deck,
}

/// What an address is parsed into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    /// A seat on the sender's own team.
    Mate { address: String },
    /// A seat on the team of `team`'s id.
    OnTeam { address: String, team: String },
}

/// `text` as an address — the halves trimmed of what a seat's address is —
/// or none: nothing typed, or an `@` with a blank half.
pub fn parse(text: &str) -> Option<Address> {
    let text = text.trim_matches(blank);
    match text.split_once('@') {
        None if text.is_empty() => None,
        None => Some(Address::Mate { address: text.to_string() }),
        Some((address, team)) => {
            let (address, team) = (address.trim_matches(blank), team.trim_matches(blank));
            (!address.is_empty() && !team.is_empty()).then(|| Address::OnTeam { address: address.to_string(), team: team.to_string() })
        }
    }
}

/// The address a member at `address` on team `team` is reached by from
/// anywhere: its seat and its team's id.
pub fn format(address: &str, team: &str) -> String {
    format!("{address}@{team}")
}

/// A seat that would be reached, as it is shown to `sender`: bare on its
/// own team, by its team's id on another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct Reachable {
    pub address: String,
    pub team: String,
    /// What the sender types to reach it.
    pub shown: String,
}

/// Who an address names, or why it names nobody — every arm carrying the
/// team it was asked of, so the page words it without reading the address
/// again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Resolved {
    Found { pane: String },
    /// Nobody on the sender's own team holds `address`; `open` are the
    /// seats there that would be reached.
    NoRoleHere { address: String, team: String, open: Vec<Reachable> },
    /// Nobody on `team` holds `address`; `open` are the seats there.
    NoRoleOnTeam { address: String, team: String, open: Vec<Reachable> },
    /// Nobody sits on `team` at all.
    TeamEmpty { team: String },
    /// No team within reach has the id `given` — a team's name is no id.
    NoTeam { given: String },
    /// `given` is no address: nothing typed, or a blank half of one.
    NotAnAddress { given: String },
    /// Two members of `team` hold `address`: whom a letter means cannot be
    /// told, so it reaches neither.
    HeldTwice { address: String, team: String },
}

/// Who `to` names for `sender`, as far as `reach` goes, on the deck as
/// `book` says it.
pub fn resolve(book: &AddressBook, sender: &Sender, to: &str, reach: Reach) -> Resolved {
    let Some(address) = parse(to) else {
        return Resolved::NotAnAddress { given: to.to_string() };
    };
    let (address, team, bench) = match address {
        Address::Mate { address } => match book.workspaces.iter().find(|bench| bench.id == sender.workspace) {
            Some(bench) => (address, sender.team.clone(), bench),
            None => return Resolved::NoRoleHere { address, team: sender.team.clone(), open: Vec::new() },
        },
        Address::OnTeam { address, team } => match within(book, sender, &team, reach) {
            Some(bench) => (address, team, bench),
            None => return Resolved::NoTeam { given: team },
        },
    };
    let holders: Vec<&Member> = bench.members.iter().filter(|member| member.team == team && typed(&member.seat.address) == typed(&address)).collect();
    match holders.as_slice() {
        [holder] => Resolved::Found { pane: holder.pane.clone() },
        [] => {
            let open: Vec<Reachable> = bench
                .members
                .iter()
                .filter(|member| member.team == team && member.pane != sender.pane)
                .map(|member| Reachable { address: member.seat.address.clone(), team: team.clone(), shown: shown(&member.seat.address, &team, sender) })
                .collect();
            if team == sender.team {
                Resolved::NoRoleHere { address, team, open }
            } else if bench.members.iter().any(|member| member.team == team) {
                Resolved::NoRoleOnTeam { address, team, open }
            } else {
                Resolved::TeamEmpty { team }
            }
        }
        _ => Resolved::HeldTwice { address, team },
    }
}

/// The workspace within `reach` holding the team of id `team` — the
/// sender's own looked at first.
fn within<'a>(book: &'a AddressBook, sender: &Sender, team: &str, reach: Reach) -> Option<&'a Bench> {
    let holds = |bench: &&Bench| bench.teams.iter().any(|id| id == team);
    let own = book.workspaces.iter().find(|bench| bench.id == sender.workspace).filter(holds);
    match reach {
        Reach::Workspace => own,
        Reach::Deck => own.or_else(|| book.workspaces.iter().find(holds)),
    }
}

/// `address` on `team` as `sender` reaches it.
fn shown(address: &str, team: &str, sender: &Sender) -> String {
    if team == sender.team {
        address.to_string()
    } else {
        format(address, team)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(pane: &str, team: &str, address: &str) -> Member {
        Member { pane: pane.into(), team: team.into(), seat: Seat::at(address) }
    }

    /// Two workspaces: `ws-1` with team-a (a lead, two impls) and team-b (a
    /// lead), and an empty team-e; `ws-2` with team-far (a lead).
    fn book() -> AddressBook {
        AddressBook {
            workspaces: vec![
                Bench {
                    id: "ws-1".into(),
                    teams: vec!["team-a".into(), "team-b".into(), "team-e".into()],
                    members: vec![member("p1", "team-a", "lead"), member("p2", "team-a", "impl-1"), member("p3", "team-a", "impl-2"), member("p4", "team-b", "lead")],
                },
                Bench { id: "ws-2".into(), teams: vec!["team-far".into()], members: vec![member("p9", "team-far", "lead")] },
            ],
        }
    }

    fn lead_of_a() -> Sender {
        Sender { pane: "p1".into(), team: "team-a".into(), workspace: "ws-1".into() }
    }

    fn found(pane: &str) -> Resolved {
        Resolved::Found { pane: pane.into() }
    }

    fn reachable(address: &str, team: &str, shown: &str) -> Reachable {
        Reachable { address: address.into(), team: team.into(), shown: shown.into() }
    }

    #[test]
    fn an_address_is_a_seat_bare_on_one_s_own_team_or_by_a_team_s_id() {
        assert_eq!(parse(" impl-1 "), Some(Address::Mate { address: "impl-1".into() }));
        assert_eq!(parse(" impl-1 @ team-a "), Some(Address::OnTeam { address: "impl-1".into(), team: "team-a".into() }));
        assert_eq!(parse("lead@ops@night"), Some(Address::OnTeam { address: "lead".into(), team: "ops@night".into() }), "split at the first `@`");
        for empty in ["", "  ", "@team-a", "lead@", " @ "] {
            assert_eq!(parse(empty), None, "{empty:?}");
        }
        // Trimmed of what a seat's address is trimmed of, and no more: a
        // next-line is kept by both, so the two readings stay one.
        assert_eq!(parse("\u{FEFF}lead\u{85}"), Some(Address::Mate { address: "lead\u{85}".into() }));
        assert_eq!(parse("lead\u{85}@ team-a\u{FEFF}"), Some(Address::OnTeam { address: "lead\u{85}".into(), team: "team-a".into() }), "each half the same");
        assert_eq!(format("impl-1", "team-a"), "impl-1@team-a");
        assert_eq!(parse(&format("impl-1", "team-a")), Some(Address::OnTeam { address: "impl-1".into(), team: "team-a".into() }), "what is shown is what is read");
    }

    #[test]
    fn a_bare_address_names_a_mate_however_it_is_cased_and_never_another_team_s() {
        assert_eq!(resolve(&book(), &lead_of_a(), " IMPL-1 ", Reach::Deck), found("p2"));
        let b = Sender { pane: "p4".into(), team: "team-b".into(), workspace: "ws-1".into() };
        assert_eq!(resolve(&book(), &b, "lead", Reach::Deck), found("p4"), "a team's own lead, never another's");
        assert_eq!(
            resolve(&book(), &b, "impl-1", Reach::Deck),
            Resolved::NoRoleHere { address: "impl-1".into(), team: "team-b".into(), open: vec![] },
            "a bare address never reaches another team",
        );
    }

    #[test]
    fn an_address_on_a_team_reaches_it_by_its_id_shown_bare_on_one_s_own_team() {
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@team-b", Reach::Deck), found("p4"));
        assert_eq!(resolve(&book(), &lead_of_a(), "impl-2@team-a", Reach::Deck), found("p3"), "one's own team by its id too");
        assert_eq!(
            resolve(&book(), &lead_of_a(), "impl-9", Reach::Deck),
            Resolved::NoRoleHere { address: "impl-9".into(), team: "team-a".into(), open: vec![reachable("impl-1", "team-a", "impl-1"), reachable("impl-2", "team-a", "impl-2")] },
            "the sender's own seat is no address it writes to",
        );
        assert_eq!(
            resolve(&book(), &lead_of_a(), "impl-1@team-b", Reach::Deck),
            Resolved::NoRoleOnTeam { address: "impl-1".into(), team: "team-b".into(), open: vec![reachable("lead", "team-b", "lead@team-b")] },
        );
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@team-e", Reach::Deck), Resolved::TeamEmpty { team: "team-e".into() });
    }

    #[test]
    fn a_letter_crosses_workspaces_by_a_team_s_id_and_a_door_on_a_member_never_does() {
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@team-far", Reach::Deck), found("p9"));
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@team-far", Reach::Workspace), Resolved::NoTeam { given: "team-far".into() });
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@team-b", Reach::Workspace), found("p4"), "within the workspace, any team");
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@nowhere", Reach::Deck), Resolved::NoTeam { given: "nowhere".into() });
    }

    #[test]
    fn a_team_is_named_by_its_id_alone_read_as_minted() {
        // A team's name is no fact the book holds, so no name — one shaped
        // like another team's id included — can stand for a team here: the
        // far team is the one its id names.
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@team-far", Reach::Deck), found("p9"));
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@web", Reach::Deck), Resolved::NoTeam { given: "web".into() });
        assert_eq!(resolve(&book(), &lead_of_a(), "lead@TEAM-B", Reach::Deck), Resolved::NoTeam { given: "TEAM-B".into() }, "an id is held as minted");
    }

    #[test]
    fn a_pane_s_title_or_id_names_nobody() {
        assert_eq!(
            resolve(&book(), &lead_of_a(), "p2", Reach::Deck),
            Resolved::NoRoleHere { address: "p2".into(), team: "team-a".into(), open: vec![reachable("impl-1", "team-a", "impl-1"), reachable("impl-2", "team-a", "impl-2")] },
        );
        assert!(matches!(resolve(&book(), &lead_of_a(), "Claude 3", Reach::Deck), Resolved::NoRoleHere { .. }));
    }

    #[test]
    fn two_members_on_one_address_are_refused_never_the_first_taken() {
        let mut book = book();
        book.workspaces[0].members.push(member("p6", "team-a", "Impl-1"));
        assert_eq!(resolve(&book, &lead_of_a(), "impl-1", Reach::Deck), Resolved::HeldTwice { address: "impl-1".into(), team: "team-a".into() });
        book.workspaces[0].members.push(member("p7", "team-b", "lead"));
        assert_eq!(resolve(&book, &lead_of_a(), "lead@team-b", Reach::Deck), Resolved::HeldTwice { address: "lead".into(), team: "team-b".into() });
    }

    #[test]
    fn a_sender_the_book_does_not_seat_has_no_mate_to_write_to() {
        // The book is the deck the sender was read from, so it holds the
        // sender's workspace; were it not to, nobody there is reached, and
        // no seat is offered.
        let stray = Sender { pane: "p8".into(), team: "team-z".into(), workspace: "ws-9".into() };
        for reach in [Reach::Deck, Reach::Workspace] {
            assert_eq!(resolve(&book(), &stray, "lead", reach), Resolved::NoRoleHere { address: "lead".into(), team: "team-z".into(), open: vec![] });
        }
        assert_eq!(resolve(&book(), &stray, "lead@team-far", Reach::Deck), found("p9"), "a letter by a team's id still crosses");
        assert_eq!(resolve(&book(), &stray, "lead@team-far", Reach::Workspace), Resolved::NoTeam { given: "team-far".into() }, "a door's never does");
        // Not even a bench elsewhere that lists the sender's team stands in
        // for the sender's own workspace.
        let astray = Sender { team: "team-a".into(), ..stray };
        assert_eq!(resolve(&book(), &astray, "impl-1", Reach::Deck), Resolved::NoRoleHere { address: "impl-1".into(), team: "team-a".into(), open: vec![] });
    }

    #[test]
    fn what_is_no_address_is_said_so() {
        for given in ["", " ", "@team-b", "lead@"] {
            assert_eq!(resolve(&book(), &lead_of_a(), given, Reach::Deck), Resolved::NotAnAddress { given: given.into() }, "{given:?}");
        }
    }

    /// The grammar as the page formats it, for the one the page keeps until
    /// mail's delivery moves: what Rust shows and reads.
    #[test]
    fn the_mail_address_examples_are_written_beside_the_exported_types() {
        let examples: Vec<serde_json::Value> = [("impl-1", "team-3f9a1c20"), ("lead", "team-1"), ("deep-reviewer-2", "team-a")]
            .into_iter()
            .map(|(address, team)| {
                let formatted = format(address, team);
                assert_eq!(parse(&formatted), Some(Address::OnTeam { address: address.into(), team: team.into() }));
                serde_json::json!({ "address": address, "team": team, "formatted": formatted })
            })
            .collect();
        let text = format!(
            "// Written by the roles crate's test `the_mail_address_examples_are_written_beside_the_exported_types`. Do not edit.\n\n/** A seat and its team's id, and the mail address Rust shows for them — the one it reads. */\nexport const mailAddressExamples: {{ address: string; team: string; formatted: string }}[] = {};\n",
            serde_json::to_string_pretty(&examples).expect("json")
        );
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("roles");
        let path = dir.join("mailAddressExamples.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&path, text).expect("written");
        }
    }
}
