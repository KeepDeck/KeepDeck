//! A team's addresses and its shape, judged against the catalog's roles —
//! plain functions every door onto a team asks, so a shape one door refuses
//! cannot come in through another.
//!
//! An ADDRESS is what teammates type: a singleton's id (`lead`), or a
//! repeatable role's id and its holder's number (`impl-2`). It is read
//! leniently — trimmed, in lowercase, the id trimmed of the spaces before
//! its dash, the number of any length — as addresses were always read, so a
//! roster kept from before reads still. Two spellings of one holder are one
//! address: every comparison is of the CANONICAL address (`impl-2`, the
//! number without leading zeros), and every address handed back is written
//! so.
//!
//! A team's SHAPE: no address twice, every address one the catalog can
//! account for, peers only with peers, and working roles only under a role
//! that leads. Empty is no shape at all, and takes a lead or a peer.
//!
//! Each answer is a code and its data, never a sentence: the page words it.

use serde::Serialize;
use ts_rs::TS;

use super::role::{Role, Standing};

/// The role an address names, and the address as it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address<'a> {
    pub role: &'a Role,
    pub canonical: String,
}

/// An address as typed addresses are taken before they are read.
fn typed(address: &str) -> String {
    address.trim().to_lowercase()
}

fn role_by_id<'a>(roles: &'a [Role], id: &str) -> Option<&'a Role> {
    roles.iter().find(|role| role.id == id)
}

/// The role `address` names among `roles`, or none for an address they
/// cannot account for — one typed before the role existed, or whose role
/// has since gone. A bare id is a SINGLETON's address only: letting
/// `reviewer` stand for `reviewer-1` would give one member two spellings.
pub fn parse_address<'a>(roles: &'a [Role], address: &str) -> Option<Address<'a>> {
    let address = typed(address);
    if let Some(exact) = role_by_id(roles, &address) {
        return (!exact.repeatable).then(|| Address { role: exact, canonical: exact.id.clone() });
    }
    // Only a TRAILING number counts, so an id may hold a dash of its own.
    let (id, number) = address.rsplit_once('-')?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let role = role_by_id(roles, id.trim()).filter(|role| role.repeatable)?;
    let number = number.trim_start_matches('0');
    Some(Address { role, canonical: format!("{}-{}", role.id, if number.is_empty() { "0" } else { number }) })
}

/// What `address` is compared as: the canonical address, or — for one the
/// catalog cannot account for — the address as typed.
fn key(roles: &[Role], address: &str) -> String {
    parse_address(roles, address).map_or_else(|| typed(address), |known| known.canonical)
}

/// The address the `ordinal`th holder of `role` answers to: a singleton IS
/// its id; a repeatable one carries the number, the only thing that tells
/// two holders apart.
fn address_of(role: &Role, ordinal: u64) -> String {
    if role.repeatable {
        format!("{}-{ordinal}", role.id)
    } else {
        role.id.clone()
    }
}

/// A free address for `role` beside `taken` — its first free number, not
/// the next after the highest — or none for a singleton already held:
/// never a second `lead`. Numbering is the deck's job, never the person's.
pub fn mint_address(roles: &[Role], role: &Role, taken: &[String]) -> Option<String> {
    let held: Vec<String> = taken.iter().map(|address| key(roles, address)).collect();
    if !role.repeatable {
        return (!held.contains(&role.id)).then(|| role.id.clone());
    }
    // One more candidate than there are taken addresses: one is free.
    (1..=held.len() as u64 + 1).map(|ordinal| address_of(role, ordinal)).find(|address| !held.contains(address))
}

/// Why a team's addresses make no team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum RosterProblem {
    /// Two members share `address`: an address has to be unique to reach
    /// anyone.
    Repeated { address: String },
    /// No role of the catalog answers to `address`.
    Unknown { address: String },
    /// Peers beside a lead or a working role: a team is either led or
    /// flat.
    Mixed,
    /// Working roles with no role that leads: their charters take direction
    /// from one that is not there.
    Leaderless,
}

/// What a team's addresses come to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Roster {
    /// A team, under these addresses as they are written.
    Team { addresses: Vec<String> },
    /// No team, and why.
    NoTeam { problem: RosterProblem },
}

/// What `addresses` come to as a team: the roster's own door — every member
/// listed, as a change of who holds what is settled.
pub fn roster(roles: &[Role], addresses: &[String]) -> Roster {
    match roster_problem(roles, addresses) {
        Some(problem) => Roster::NoTeam { problem },
        None => Roster::Team { addresses: addresses.iter().map(|address| key(roles, address)).collect() },
    }
}

/// Why `addresses` make no team, or none when they make one — the one
/// grammar of a team's shape.
pub fn roster_problem(roles: &[Role], addresses: &[String]) -> Option<RosterProblem> {
    let mut seen: Vec<String> = Vec::new();
    let (mut leads, mut reports, mut peers) = (0, 0, 0);
    for address in addresses {
        let key = key(roles, address);
        if seen.contains(&key) {
            return Some(RosterProblem::Repeated { address: address.clone() });
        }
        seen.push(key);
        let Some(known) = parse_address(roles, address) else {
            return Some(RosterProblem::Unknown { address: address.clone() });
        };
        match known.role.standing {
            Standing::Leads => leads += 1,
            Standing::Reports => reports += 1,
            Standing::Peer => peers += 1,
        }
    }
    // No count of leads: the lead is a singleton, so a second one is the
    // repeated address above.
    if peers > 0 && (leads > 0 || reports > 0) {
        return Some(RosterProblem::Mixed);
    }
    if reports > 0 && leads == 0 {
        return Some(RosterProblem::Leaderless);
    }
    None
}

/// A role a team can take next, by id, and the address it would take.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct OpenRole {
    pub role: String,
    pub address: String,
}

/// The roles a team holding `held` can take its NEXT member under, in the
/// catalog's order, each with the address it would be minted as — only
/// what [`roster_problem`] accepts, so what a picker offers and what a
/// landing admits are one answer.
pub fn open_to(roles: &[Role], held: &[String]) -> Vec<OpenRole> {
    roles
        .iter()
        .filter_map(|role| {
            let address = mint_address(roles, role, held)?;
            roster_problem(roles, &with(held, &address)).is_none().then(|| OpenRole { role: role.id.clone(), address })
        })
        .collect()
}

/// Why a role cannot be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub enum RoleRefused {
    /// None was named.
    Missing,
    /// The address is held on the team.
    Taken,
    /// No role of the catalog answers to it.
    Unknown,
    /// The team's shape cannot take it.
    Misfit,
}

/// Why a member was not taken under `address`, and the roles the team
/// would take instead — what a picker offers in its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct RoleRefusal {
    pub why: RoleRefused,
    pub address: String,
    pub open: Vec<OpenRole>,
}

/// What a team makes of a member asked onto it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Admission {
    /// Taken, under `address`.
    Admitted { address: String },
    Refused { refusal: RoleRefusal },
}

/// What a team makes of members asked onto it together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Seating {
    /// Every one taken, under these addresses, in order.
    Seated { addresses: Vec<String> },
    /// The first one refused, and why: none is taken.
    Refused { refusal: RoleRefusal },
}

fn refused(roles: &[Role], why: RoleRefused, address: String, held: &[String]) -> Admission {
    Admission::Refused { refusal: RoleRefusal { why, address, open: open_to(roles, held) } }
}

fn with(held: &[String], address: &str) -> Vec<String> {
    held.iter().cloned().chain([address.to_string()]).collect()
}

/// The member asked onto a team holding `held`: an address is honoured as
/// it is; a repeatable ROLE's id asks for any holder of it, and takes its
/// next free address; nothing asked is refused — a role is chosen, never
/// defaulted into.
pub fn admit(roles: &[Role], held: &[String], asked: Option<&str>) -> Admission {
    let asked = asked.map(typed).unwrap_or_default();
    if asked.is_empty() {
        return refused(roles, RoleRefused::Missing, asked, held);
    }
    let wanted = match role_by_id(roles, &asked).filter(|role| role.repeatable) {
        Some(repeatable) => mint_address(roles, repeatable, held).unwrap_or(asked),
        None => asked,
    };
    let Some(known) = parse_address(roles, &wanted) else {
        return refused(roles, RoleRefused::Unknown, wanted, held);
    };
    let wanted = known.canonical;
    if held.iter().any(|address| key(roles, address) == wanted) {
        return refused(roles, RoleRefused::Taken, wanted, held);
    }
    // The team as it would be with the newcomer on it.
    if roster_problem(roles, &with(held, &wanted)).is_some() {
        return refused(roles, RoleRefused::Misfit, wanted, held);
    }
    Admission::Admitted { address: wanted }
}

/// `asks`, one after another, onto a team holding `held`: each judged with
/// the ones before it on the team — so members landing together are judged
/// against one catalog, as one team.
pub fn admit_all(roles: &[Role], held: &[String], asks: &[Option<String>]) -> Seating {
    let mut team = held.to_vec();
    let mut addresses = Vec::new();
    for asked in asks {
        match admit(roles, &team, asked.as_deref()) {
            Admission::Admitted { address } => {
                team.push(address.clone());
                addresses.push(address);
            }
            Admission::Refused { refusal } => return Seating::Refused { refusal },
        }
    }
    Seating::Seated { addresses }
}

/// The address a member keeps when it is MOVED onto a team holding `held`
/// — nobody is there to ask, so it is the one it had while that is free,
/// else the next free number of the same role. A singleton held already, or
/// a shape the team refuses, cannot be carried: the person picks.
pub fn carry(roles: &[Role], held: &[String], address: &str) -> Admission {
    let Some(known) = parse_address(roles, address) else {
        return refused(roles, RoleRefused::Unknown, typed(address), held);
    };
    let address = known.canonical;
    let carried = if held.iter().any(|other| key(roles, other) == address) { mint_address(roles, known.role, held) } else { Some(address.clone()) };
    let Some(carried) = carried else {
        return refused(roles, RoleRefused::Taken, address, held);
    };
    if roster_problem(roles, &with(held, &carried)).is_some() {
        return refused(roles, RoleRefused::Misfit, address, held);
    }
    Admission::Admitted { address: carried }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::domain::catalog::merge;
    use crate::domain::file::read_entry;

    /// The built-ins, and `docs-tools`: a repeatable working role whose id
    /// holds a dash of its own.
    fn roles() -> Vec<Role> {
        let docs = r#"{"label":"Docs","summary":"writes","charter":["You WRITE."]}"#;
        merge(&BTreeMap::from([("docs-tools".to_string(), read_entry(docs.as_bytes()))])).roles
    }

    fn addresses(list: &[&str]) -> Vec<String> {
        list.iter().map(|address| address.to_string()).collect()
    }

    fn parsed(address: &str) -> Option<(String, String)> {
        let roles = roles();
        parse_address(&roles, address).map(|known| (known.role.id.clone(), known.canonical))
    }

    fn of(role: &str, canonical: &str) -> Option<(String, String)> {
        Some((role.into(), canonical.into()))
    }

    fn admitted(address: &str) -> Admission {
        Admission::Admitted { address: address.into() }
    }

    fn why(admission: &Admission) -> Option<(RoleRefused, &str)> {
        match admission {
            Admission::Refused { refusal } => Some((refusal.why, refusal.address.as_str())),
            Admission::Admitted { .. } => None,
        }
    }

    fn seat_refused(seating: &Seating) -> Option<(RoleRefused, &str)> {
        match seating {
            Seating::Refused { refusal } => Some((refusal.why, refusal.address.as_str())),
            Seating::Seated { .. } => None,
        }
    }

    #[test]
    fn an_address_answers_however_it_was_typed_and_is_written_one_way() {
        assert_eq!(parsed(" Lead "), of("lead", "lead"));
        assert_eq!(parsed("IMPL-2"), of("impl", "impl-2"));
        // As addresses were always read, so a roster kept from before
        // still reads — and names the holder it always named.
        assert_eq!(parsed("impl -1"), of("impl", "impl-1"));
        assert_eq!(parsed("impl-01"), of("impl", "impl-1"));
        assert_eq!(parsed("impl-0"), of("impl", "impl-0"));
        assert_eq!(parsed("impl-99999999999999999999"), of("impl", "impl-99999999999999999999"), "a number of any length");
    }

    #[test]
    fn a_bare_id_is_a_singleton_s_address_only() {
        assert_eq!(parsed("lead"), of("lead", "lead"));
        assert_eq!(parsed("impl"), None, "impl-1 has one spelling");
        assert_eq!(parsed("lead-1"), None, "a singleton is never numbered");
    }

    #[test]
    fn an_address_the_catalog_cannot_account_for_names_nobody() {
        for address in ["", "wizard-1", "impl-", "-1", "impl-x", "impl-1a", "impl 1", "impl- 1"] {
            assert_eq!(parsed(address), None, "{address:?}");
        }
    }

    #[test]
    fn only_a_trailing_number_counts_so_an_id_may_hold_a_dash() {
        assert_eq!(parsed("docs-tools-3"), of("docs-tools", "docs-tools-3"));
        assert_eq!(parsed("docs-tools"), None);
    }

    #[test]
    fn a_repeatable_role_takes_its_first_free_number() {
        let roles = roles();
        let impl_ = role_by_id(&roles, "impl").unwrap();
        assert_eq!(mint_address(&roles, impl_, &addresses(&[])), Some("impl-1".into()));
        assert_eq!(mint_address(&roles, impl_, &addresses(&["impl-2", "lead"])), Some("impl-1".into()), "not the next after the highest");
        assert_eq!(mint_address(&roles, impl_, &addresses(&[" IMPL-1 ", "impl-2"])), Some("impl-3".into()), "held as typed");
        assert_eq!(mint_address(&roles, impl_, &addresses(&["impl -1", "impl-02"])), Some("impl-3".into()), "held under another spelling");
    }

    #[test]
    fn a_singleton_held_already_takes_no_second_address() {
        let roles = roles();
        let lead = role_by_id(&roles, "lead").unwrap();
        assert_eq!(mint_address(&roles, lead, &addresses(&["impl-1"])), Some("lead".into()));
        assert_eq!(mint_address(&roles, lead, &addresses(&["Lead"])), None);
    }

    #[test]
    fn two_spellings_of_one_holder_are_one_address() {
        let roles = roles();
        assert_eq!(roster_problem(&roles, &addresses(&["lead", "impl-1", "impl -1"])), Some(RosterProblem::Repeated { address: "impl -1".into() }));
        assert_eq!(why(&admit(&roles, &addresses(&["lead", "impl -1"]), Some("impl-01"))), Some((RoleRefused::Taken, "impl-1")));
        assert_eq!(carry(&roles, &addresses(&["lead", "impl-01"]), "impl-1"), admitted("impl-2"));
        let kept = addresses(&["lead", "impl -1"]);
        assert_eq!(open_to(&roles, &kept)[0], OpenRole { role: "impl".into(), address: "impl-2".into() }, "a roster kept from before is joinable");
        assert_eq!(roster(&roles, &kept), Roster::Team { addresses: addresses(&["lead", "impl-1"]) }, "and written one way");
    }

    #[test]
    fn a_team_is_empty_led_or_flat() {
        let roles = roles();
        for team in [&[][..], &["lead"], &["lead", "impl-1", "reviewer-1"], &["peer-1", "peer-2"]] {
            assert_eq!(roster_problem(&roles, &addresses(team)), None, "{team:?}");
        }
    }

    #[test]
    fn a_team_holds_no_address_twice_and_none_the_catalog_lacks() {
        let roles = roles();
        assert_eq!(roster_problem(&roles, &addresses(&["lead", " LEAD"])), Some(RosterProblem::Repeated { address: " LEAD".into() }));
        assert_eq!(roster_problem(&roles, &addresses(&["lead", "wizard-1"])), Some(RosterProblem::Unknown { address: "wizard-1".into() }));
        assert_eq!(roster_problem(&roles, &addresses(&["wizard-1", "wizard-1"])), Some(RosterProblem::Unknown { address: "wizard-1".into() }), "said for the first it meets");
    }

    #[test]
    fn peers_stand_only_with_peers_and_working_roles_only_under_a_lead() {
        let roles = roles();
        assert_eq!(roster_problem(&roles, &addresses(&["peer-1", "lead"])), Some(RosterProblem::Mixed));
        assert_eq!(roster_problem(&roles, &addresses(&["peer-1", "impl-1"])), Some(RosterProblem::Mixed));
        assert_eq!(roster_problem(&roles, &addresses(&["impl-1", "reviewer-1"])), Some(RosterProblem::Leaderless));
    }

    #[test]
    fn an_empty_team_is_open_to_a_lead_or_a_peer() {
        let roles = roles();
        let open = open_to(&roles, &[]);
        assert_eq!(open, [OpenRole { role: "lead".into(), address: "lead".into() }, OpenRole { role: "peer".into(), address: "peer-1".into() }]);
    }

    #[test]
    fn a_led_team_is_open_to_its_working_roles_at_their_next_address() {
        let roles = roles();
        let open = open_to(&roles, &addresses(&["lead", "impl-1"]));
        let ids: Vec<&str> = open.iter().map(|open| open.role.as_str()).collect();
        assert_eq!(ids, ["impl", "reviewer", "tester", "analyst", "docs-tools"], "never a second lead, never a peer");
        assert_eq!(open[0].address, "impl-2");
    }

    #[test]
    fn a_flat_team_is_open_to_another_peer_and_a_team_it_cannot_read_to_none() {
        let roles = roles();
        assert_eq!(open_to(&roles, &addresses(&["peer-1"])), [OpenRole { role: "peer".into(), address: "peer-2".into() }]);
        assert_eq!(open_to(&roles, &addresses(&["lead", "gone-1"])), [], "a holder of a role the catalog lost");
    }

    #[test]
    fn an_address_asked_for_is_honoured_when_free_known_and_fitting() {
        let roles = roles();
        assert_eq!(admit(&roles, &addresses(&["lead"]), Some("reviewer-1")), admitted("reviewer-1"));
        assert_eq!(admit(&roles, &addresses(&[]), Some(" Lead ")), admitted("lead"), "written as an address is typed");
        assert_eq!(admit(&roles, &addresses(&[]), Some("peer-2")), admitted("peer-2"));
    }

    #[test]
    fn a_repeatable_role_asked_for_takes_its_next_free_address() {
        let roles = roles();
        assert_eq!(admit(&roles, &addresses(&["lead", "impl-1"]), Some("Impl")), admitted("impl-2"));
        assert_eq!(admit(&roles, &addresses(&[]), Some("peer")), admitted("peer-1"));
    }

    #[test]
    fn a_member_asked_for_is_refused_for_the_first_thing_it_fails() {
        let roles = roles();
        let lead = addresses(&["lead"]);
        assert_eq!(why(&admit(&roles, &lead, None)), Some((RoleRefused::Missing, "")));
        assert_eq!(why(&admit(&roles, &lead, Some("  "))), Some((RoleRefused::Missing, "")), "blank is none");
        assert_eq!(why(&admit(&roles, &lead, Some("wizard-1"))), Some((RoleRefused::Unknown, "wizard-1")));
        assert_eq!(why(&admit(&roles, &addresses(&["lead", "impl-1"]), Some(" Impl-1 "))), Some((RoleRefused::Taken, "impl-1")), "never substituted");
        assert_eq!(why(&admit(&roles, &lead, Some("lead"))), Some((RoleRefused::Taken, "lead")));
        assert_eq!(why(&admit(&roles, &lead, Some("peer"))), Some((RoleRefused::Misfit, "peer-1")));
        assert_eq!(why(&admit(&roles, &addresses(&[]), Some("impl-1"))), Some((RoleRefused::Misfit, "impl-1")));
        assert_eq!(why(&admit(&roles, &addresses(&["peer-1"]), Some("lead"))), Some((RoleRefused::Misfit, "lead")));
    }

    #[test]
    fn a_refusal_says_what_the_team_would_take_instead() {
        let roles = roles();
        let Admission::Refused { refusal } = admit(&roles, &addresses(&["lead"]), None) else { panic!("admitted") };
        assert_eq!(refusal.open, open_to(&roles, &addresses(&["lead"])));
        assert!(refusal.open.iter().any(|open| open.address == "impl-1") && !refusal.open.iter().any(|open| open.role == "lead"));
    }

    #[test]
    fn a_team_s_addresses_come_back_as_they_are_written() {
        let roles = roles();
        assert_eq!(roster(&roles, &addresses(&[" Lead", "IMPL-2 "])), Roster::Team { addresses: addresses(&["lead", "impl-2"]) });
        assert_eq!(roster(&roles, &addresses(&["impl-1"])), Roster::NoTeam { problem: RosterProblem::Leaderless });
    }

    #[test]
    fn members_asked_together_are_judged_each_with_the_ones_before_it() {
        let roles = roles();
        let asks = [Some("lead".to_string()), Some("impl".to_string()), Some("impl".to_string())];
        assert_eq!(admit_all(&roles, &[], &asks), Seating::Seated { addresses: addresses(&["lead", "impl-1", "impl-2"]) });
        let refused = admit_all(&roles, &[], &[Some("impl".into()), Some("lead".into())]);
        assert_eq!(seat_refused(&refused), Some((RoleRefused::Misfit, "impl-1")), "a working role first has no lead yet");
        let twice = admit_all(&roles, &[], &[Some("lead".into()), Some("lead".into())]);
        assert_eq!(seat_refused(&twice), Some((RoleRefused::Taken, "lead")));
        assert_eq!(admit_all(&roles, &addresses(&["lead"]), &[]), Seating::Seated { addresses: vec![] });
    }

    #[test]
    fn a_moved_member_keeps_its_address_or_its_role_s_next_number() {
        let roles = roles();
        assert_eq!(carry(&roles, &addresses(&["lead"]), "reviewer-2"), admitted("reviewer-2"));
        assert_eq!(carry(&roles, &addresses(&["lead", "impl-1", "IMPL-2"]), "impl-1"), admitted("impl-3"));
        assert_eq!(carry(&roles, &[], "lead"), admitted("lead"), "a team the move mints");
        assert_eq!(carry(&roles, &[], " Peer-2 "), admitted("peer-2"));
    }

    /// What the page's own reading of an address must agree with while it
    /// keeps one (mail, the briefing, the board's caller): a catalog, and
    /// addresses typed every way that matters, each with what Rust reads in
    /// it — so the two readings cannot drift apart unseen.
    #[test]
    fn the_address_examples_are_written_beside_the_exported_types() {
        let roles = roles();
        let typed = [
            "lead", " Lead ", "LEAD", "lead-1", "impl", "impl-1", "IMPL-2 ", "impl-01", "impl-0", "impl -1", "impl-99999999999999999999", "peer-3", "docs-tools",
            "docs-tools-3", "wizard-1", "gone-1", "", "impl-", "-1", "impl 1", "impl- 1",
        ];
        let examples: Vec<serde_json::Value> = typed
            .iter()
            .map(|address| {
                let known = parse_address(&roles, address);
                serde_json::json!({
                    "address": address,
                    "role": known.as_ref().map(|known| known.role.id.clone()),
                    "leads": known.is_some_and(|known| known.role.standing == Standing::Leads),
                })
            })
            .collect();
        let text = format!(
            "// Written by the roles crate's test `the_address_examples_are_written_beside_the_exported_types`. Do not edit.\n\nimport type {{ Role }} from \"./Role\";\n\n/** The catalog the examples are read against: the built-ins, and a repeatable role whose id holds a dash. */\nexport const addressCatalog: Role[] = {};\n\n/** Each address as typed, and the role Rust reads in it — none for an address the catalog cannot account for. */\nexport const addressExamples: {{ address: string; role: string | null; leads: boolean }}[] = {};\n",
            serde_json::to_string_pretty(&roles).expect("json"),
            serde_json::to_string_pretty(&examples).expect("json")
        );
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("roles");
        let path = dir.join("addressExamples.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&path, text).expect("written");
        }
    }

    #[test]
    fn a_moved_member_whose_role_cannot_come_is_refused() {
        let roles = roles();
        assert_eq!(why(&carry(&roles, &addresses(&["lead"]), "lead")), Some((RoleRefused::Taken, "lead")));
        assert_eq!(why(&carry(&roles, &addresses(&["lead"]), "peer-1")), Some((RoleRefused::Misfit, "peer-1")));
        assert_eq!(why(&carry(&roles, &addresses(&["peer-1"]), "impl-1")), Some((RoleRefused::Misfit, "impl-1")));
        assert_eq!(why(&carry(&roles, &[], "impl-1")), Some((RoleRefused::Misfit, "impl-1")), "no lead to report to");
        assert_eq!(why(&carry(&roles, &[], "gone-1")), Some((RoleRefused::Unknown, "gone-1")));
    }
}
