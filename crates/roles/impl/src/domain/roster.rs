//! A team's seats and its shape, judged against the catalog's roles — plain
//! functions every door onto a team asks, so a shape one door refuses cannot
//! come in through another.
//!
//! A SEAT is where a member sits. Its ADDRESS is what teammates type: its
//! role's PSEUDONYM — the head's [`HEAD`], a singleton's own (`architect`),
//! or a repeatable one and its holder's number (`impl-2`). Beside it a seat
//! names the role on it when the address spells another: a role that
//! implements a built-in's pseudonym sits where that one does — one of the
//! user's own heads at `lead`, `deep-reviewer` at `reviewer-2` — and gives
//! the charter and the grants, never the address. So tasks and mail that say
//! `lead` stay with the head whoever holds it, and an address is one member
//! whichever role of its pseudonym is on it.
//!
//! The role of a seat is ONE function, [`seat_role`], and every rule that
//! asks what a member is asks it. Its first half reads the seat as text —
//! the role named beside the address, else the id the address spells, and
//! whether the address numbers a holder; the catalog is not needed, since
//! no id ends the way holders are numbered. Its second half asks the
//! catalog for that role and holds it to the seat: the address is the
//! role's pseudonym, numbered when the pseudonym numbers its holders and
//! bare when it does not, and a role is named beside it only when it spells
//! another. A seat that fails either is no role: it grants nothing, and no
//! team stands on it. The head's place needs no rule of its own: the one
//! pseudonym that leads is the head's address.
//!
//! An address is read leniently — the id trimmed of the spaces before its
//! dash, the number of any length — as addresses were always read, so a
//! roster kept from before reads still. An address IS its spelling, trimmed
//! and in lowercase: that is what the deck, the board and mail hold a member
//! by, so `impl-1` and `impl-01` are two addresses, as they always were.
//!
//! A team's SHAPE: one head, no address twice, every seat one the catalog
//! can account for, peers only with peers, and working roles only under a
//! role that leads. Empty is no shape at all, and takes a head or a peer.
//!
//! Each answer is a code and its data, never a sentence: the page words it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::role::{Capability, Grants, PowerRefusal, Role, Standing};

/// The address of a team's head, whichever role holds the place: what
/// charters, mail and the board say for it.
pub const HEAD: &str = "lead";

/// Where a member sits: its address, and the role on it when that is not the
/// one the address spells — a head of the user's own, `chief` at `lead`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct Seat {
    pub address: String,
    pub role_id: Option<String>,
}

impl Seat {
    /// A seat that names no role beside its address.
    pub fn at(address: impl Into<String>) -> Seat {
        Seat { address: address.into(), role_id: None }
    }
}

/// What an address is trimmed of: the blanks the page's reading trims too
/// (JavaScript's `trim`) — Unicode's white space and U+FEFF, but not U+0085
/// — so the two readings take the same addresses.
pub(crate) fn blank(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}'
}

/// An address as it is held and compared: trimmed, and in lowercase.
pub(crate) fn typed(address: &str) -> String {
    address.trim_matches(blank).to_lowercase()
}

fn role_by_id<'a>(roles: &'a [Role], id: &str) -> Option<&'a Role> {
    roles.iter().find(|role| role.id == id)
}

/// A seat read as text, before any catalog is asked.
pub(crate) struct Named {
    /// The id of the role on the seat: the one named beside the address,
    /// else the one the address spells.
    pub id: String,
    /// The pseudonym the address spells: all of it, or what stands before
    /// its number.
    stem: String,
    /// The address numbers a holder: it ends in a dash and digits.
    numbered: bool,
}

/// The first half of a seat's role: what the seat names, read as text. Only
/// a TRAILING number counts, so an id may hold a dash of its own.
pub(crate) fn named(seat: &Seat) -> Named {
    let address = typed(&seat.address);
    let (stem, numbered) = match address.rsplit_once('-') {
        Some((stem, number)) if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) => (stem.trim_matches(blank).to_string(), true),
        _ => (address, false),
    };
    let id = seat.role_id.as_deref().map(typed).unwrap_or_else(|| stem.clone());
    Named { id, stem, numbered }
}

/// Whether `seat` is the head's place: the one answer to who leads a team,
/// for the catalog's own judges and the glue's alike.
pub fn at_head(seat: &Seat) -> bool {
    typed(&seat.address) == HEAD
}

/// The role on `seat` among `roles`, or none for a seat they cannot account
/// for — an address typed before the role existed, a role since gone, or a
/// role the seat cannot hold. The address is the role's pseudonym, and a
/// bare one is a SINGLETON's only: letting `reviewer` stand for
/// `reviewer-1` would give one member two spellings — as would naming a
/// role beside the address that already spells it.
pub fn seat_role<'a>(roles: &'a [Role], seat: &Seat) -> Option<&'a Role> {
    let named = named(seat);
    let role = role_by_id(roles, &named.id)?;
    if named.stem != role.pseudonym || named.numbered != role.repeatable {
        return None;
    }
    if seat.role_id.is_some() && named.stem == role.id {
        return None;
    }
    Some(role)
}

/// What the role on `seat` grants among `roles`: the one answer to what a
/// member may do, for the catalog's own judges and the glue's alike. A seat
/// they cannot account for grants nothing — a role since lost, or one its
/// place cannot hold, is no power anywhere.
pub fn seat_grants(roles: &[Role], seat: &Seat) -> Grants {
    seat_role(roles, seat).map(|role| role.grants.clone()).unwrap_or_default()
}

/// Who runs the board of a team holding `held`: every seat whose role
/// grants it, the head's place first, the rest in the team's order. The
/// first is whoever is spoken to when one is.
pub fn board_runners(roles: &[Role], held: &[Seat]) -> Vec<Seat> {
    let (head, rest): (Vec<Seat>, Vec<Seat>) = held.iter().filter(|seat| seat_grants(roles, seat).may(Capability::ManageBoard)).cloned().partition(at_head);
    head.into_iter().chain(rest).collect()
}

/// What a seat names, said where its role is not known: the role named
/// beside the address, else the address.
fn name_of(seat: &Seat) -> String {
    seat.role_id.clone().unwrap_or_else(|| seat.address.clone())
}

/// The seat `role` takes at `address`: the role named beside it only when
/// the address spells another.
fn seat_at(role: &Role, address: String) -> Seat {
    let spelled = named(&Seat::at(address.clone())).id;
    Seat { role_id: (spelled != role.id).then(|| role.id.clone()), address }
}

/// The address the `ordinal`th holder of a repeatable `role`'s pseudonym
/// answers to: the number is the only thing that tells two holders apart,
/// whichever role of the pseudonym each holds.
fn numbered(role: &Role, ordinal: u64) -> String {
    format!("{}-{ordinal}", role.pseudonym)
}

/// Where a role held once per team sits: at its pseudonym — the head's
/// place, for one that leads.
fn home(role: &Role) -> String {
    role.pseudonym.clone()
}

/// A free seat for `role` beside `taken` — a repeatable pseudonym's first
/// free number, not the next after the highest, counted over every role of
/// it; a role held once its [`home`] — or none when that place is held:
/// never a second head. Numbering is the deck's job, never the person's.
fn mint(role: &Role, taken: &[Seat]) -> Option<Seat> {
    let held: Vec<String> = taken.iter().map(|seat| typed(&seat.address)).collect();
    let address = if role.repeatable {
        // One more candidate than there are taken addresses: one is free.
        (1..=held.len() as u64 + 1).map(|ordinal| numbered(role, ordinal)).find(|address| !held.contains(address))?
    } else {
        Some(home(role)).filter(|home| !held.contains(home))?
    };
    Some(seat_at(role, address))
}

/// Why a team's seats make no team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum RosterProblem {
    /// Two members sit at the head's place: a team has one head.
    TwoHeads,
    /// Two members share `address`: an address has to be unique to reach
    /// anyone.
    Repeated { address: String },
    /// No role of the catalog answers to `name` — what a seat names: the
    /// role beside its address, else the address.
    Unknown { name: String },
    /// Peers beside a lead or a working role: a team is either led or
    /// flat.
    Mixed,
    /// Working roles with no role that leads: their charters take direction
    /// from one that is not there.
    Leaderless,
}

/// Why `seats` make no team, or none when they make one — the one grammar of
/// a team's shape.
pub fn roster_problem(roles: &[Role], seats: &[Seat]) -> Option<RosterProblem> {
    // By place, and before the repeat: both heads spell the head's address.
    if seats.iter().filter(|seat| at_head(seat)).count() > 1 {
        return Some(RosterProblem::TwoHeads);
    }
    let mut seen: Vec<String> = Vec::new();
    let (mut leads, mut reports, mut peers) = (0, 0, 0);
    for seat in seats {
        let key = typed(&seat.address);
        if seen.contains(&key) {
            return Some(RosterProblem::Repeated { address: seat.address.clone() });
        }
        seen.push(key);
        let Some(role) = seat_role(roles, seat) else {
            return Some(RosterProblem::Unknown { name: name_of(seat) });
        };
        match role.standing {
            Standing::Leads => leads += 1,
            Standing::Reports => reports += 1,
            Standing::Peer => peers += 1,
        }
    }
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
pub fn open_to(roles: &[Role], held: &[Seat]) -> Vec<OpenRole> {
    roles
        .iter()
        .filter_map(|role| {
            let seat = mint(role, held)?;
            roster_problem(roles, &with(held, &seat)).is_none().then(|| OpenRole { role: role.id.clone(), address: seat.address })
        })
        .collect()
}

/// Why a role cannot be taken.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum RoleRefused {
    /// None was named.
    Missing,
    /// The address is held on the team.
    Taken,
    /// No role of the catalog answers to it.
    Unknown,
    /// The team with the member on it would be no team, and why.
    Misfit { problem: RosterProblem },
}

/// Why a member was not taken under `address` — for a role not known, what
/// the seat names — and the roles the team would take instead: what a
/// picker offers in its place.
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
    /// Taken, at `seat`.
    Admitted { seat: Seat },
    Refused { refusal: RoleRefusal },
}

/// What a team makes of members asked onto it together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Seating {
    /// Every one taken, at these seats, in order.
    Seated { seats: Vec<Seat> },
    /// The first one refused, and why: none is taken.
    Refused { refusal: RoleRefusal },
}

/// Why a member was not taken under `address` onto a team holding `held`,
/// with what the team would take instead.
fn refusal(roles: &[Role], why: RoleRefused, address: String, held: &[Seat]) -> RoleRefusal {
    RoleRefusal { why, address, open: open_to(roles, held) }
}

fn refused(roles: &[Role], why: RoleRefused, address: String, held: &[Seat]) -> Admission {
    Admission::Refused { refusal: refusal(roles, why, address, held) }
}

fn with(held: &[Seat], seat: &Seat) -> Vec<Seat> {
    held.iter().cloned().chain([seat.clone()]).collect()
}

/// `seat` onto a team holding `held`: refused while its role is not known,
/// its address is held, or the team with it on would be none.
fn seated(roles: &[Role], held: &[Seat], seat: Seat) -> Admission {
    if seat_role(roles, &seat).is_none() {
        return refused(roles, RoleRefused::Unknown, name_of(&seat), held);
    }
    let address = typed(&seat.address);
    if held.iter().any(|other| typed(&other.address) == address) {
        return refused(roles, RoleRefused::Taken, address, held);
    }
    if let Some(problem) = roster_problem(roles, &with(held, &seat)) {
        return refused(roles, RoleRefused::Misfit { problem }, address, held);
    }
    Admission::Admitted { seat: Seat { address, role_id: seat.role_id } }
}

/// The member asked onto a team holding `held`: an address is honoured as
/// it is; a ROLE's id asks for its place — its repeatable pseudonym's next
/// free number, counted over every role of it, or the one place of a
/// pseudonym held once, the head's for a role that leads; nothing asked is
/// refused — a role is chosen, never defaulted into.
pub fn admit(roles: &[Role], held: &[Seat], asked: Option<&str>) -> Admission {
    let asked = asked.map(typed).unwrap_or_default();
    if asked.is_empty() {
        return refused(roles, RoleRefused::Missing, asked, held);
    }
    let seat = match role_by_id(roles, &asked) {
        // Held already, a role held once is still asked at its home: the
        // refusal names it.
        Some(role) => mint(role, held).unwrap_or_else(|| seat_at(role, home(role))),
        None => Seat::at(asked),
    };
    seated(roles, held, seat)
}

/// `asks`, one after another, onto a team holding `held`: each judged with
/// the ones before it on the team — so members landing together are judged
/// against one catalog, as one team.
pub fn admit_all(roles: &[Role], held: &[Seat], asks: &[Option<String>]) -> Seating {
    let mut team = held.to_vec();
    let mut seats = Vec::new();
    for asked in asks {
        match admit(roles, &team, asked.as_deref()) {
            Admission::Admitted { seat } => {
                team.push(seat.clone());
                seats.push(seat);
            }
            Admission::Refused { refusal } => return Seating::Refused { refusal },
        }
    }
    Seating::Seated { seats }
}

/// The seat a member keeps when it is MOVED onto a team holding `held` —
/// nobody is there to ask, so it is the one it had while that is free, else
/// its pseudonym's next free number, with the same role on it. A singleton
/// or a head whose place is held, or a shape the team refuses, cannot be
/// carried: the person picks.
pub fn carry(roles: &[Role], held: &[Seat], seat: &Seat) -> Admission {
    let seat = Seat { address: typed(&seat.address), role_id: seat.role_id.as_deref().map(typed) };
    let Some(role) = seat_role(roles, &seat) else {
        return refused(roles, RoleRefused::Unknown, name_of(&seat), held);
    };
    let free = !held.iter().any(|other| typed(&other.address) == seat.address);
    let carried = if free { Some(seat.clone()) } else { role.repeatable.then(|| mint(role, held)).flatten() };
    let Some(carried) = carried else {
        return refused(roles, RoleRefused::Taken, seat.address, held);
    };
    seated(roles, held, carried)
}

/// The seat a member of a team takes when its role is changed to `asked`,
/// the rest of the team holding `others` as they stand. Asked the role it
/// holds — by its id or by its address — it keeps its seat, so a change that
/// changes nothing moves no address. Asked another role of the pseudonym it
/// sits at, it keeps its address with that role named beside it — the head
/// handed to a head of another role, `reviewer-2` to `deep-reviewer` — so
/// its tasks and mail stay with it. Asked a role of another pseudonym, it
/// takes that one's place as a newcomer would.
fn reseat(roles: &[Role], others: &[Seat], current: &Seat, asked: &str) -> Admission {
    let wanted = typed(asked);
    // A role's id before an address: `lead` asked of a head of another role
    // is the built-in, not the place it sits at already.
    let seat = match role_by_id(roles, &wanted) {
        Some(role) if seat_role(roles, current) == Some(role) => current.clone(),
        Some(role) => {
            let at = named(current);
            if at.stem != role.pseudonym || at.numbered != role.repeatable {
                return admit(roles, others, Some(&wanted));
            }
            seat_at(role, current.address.clone())
        }
        None if typed(&current.address) == wanted => current.clone(),
        None => return admit(roles, others, Some(&wanted)),
    };
    // The address itself is judged — never a new number for it — and kept
    // as it is held, spelling and all: the board and mail match it exactly.
    match seated(roles, others, seat.clone()) {
        Admission::Admitted { .. } => Admission::Admitted { seat },
        refused => refused,
    }
}

/// What changing a member's role comes to: the seat it takes, why the team
/// does not take it, or the powers of the one asking that do not reach it.
/// The re-role door's own answer — a seat admitted or carried is never
/// judged by an asker's powers, so this arm is no part of [`Admission`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Reassignment {
    /// Taken, at `seat`.
    Admitted { seat: Seat },
    Refused { refusal: RoleRefusal },
    /// The asker's role does not grant changing roles, or the role the seat
    /// would hold grants more than the asker's own.
    Power { refusal: PowerRefusal },
}

/// The seat a member of a team takes when `caller`, a member of the same
/// team, changes its role to `asked` — the rest of the team holding `others`
/// as they stand — or why not. The caller needs a role that grants changing
/// roles; the team must take the seat, as [`reseat`] judges it; and the role
/// on that seat grants no more than the caller's own. Judged in that order,
/// so a refusal names the first thing in the way.
pub fn reassign(roles: &[Role], caller: &Seat, others: &[Seat], current: &Seat, asked: &str) -> Reassignment {
    let grants = seat_grants(roles, caller);
    if let Err(refusal) = grants.require(Capability::ManageRoster) {
        return Reassignment::Power { refusal };
    }
    let seat = match reseat(roles, others, current, asked) {
        Admission::Admitted { seat } => seat,
        Admission::Refused { refusal } => return Reassignment::Refused { refusal },
    };
    match grants.hand_on(&seat_grants(roles, &seat)) {
        Ok(()) => Reassignment::Admitted { seat },
        Err(refusal) => Reassignment::Power { refusal },
    }
}

/// Who asks to start an agent, or to control one: the person, or an agent by
/// the seat it holds on its team, by id.
#[derive(Clone, Copy, Debug)]
pub enum Manager<'a> {
    Person,
    Agent { seat: &'a Seat, team: &'a str },
}

/// Where a new agent goes: onto a team that stands, by id, holding `held`;
/// or as the first of a team made with it, which holds nobody.
#[derive(Clone, Copy, Debug)]
pub enum Onto<'a> {
    Team { team: &'a str, held: &'a [Seat] },
    NewTeam,
}

/// Why an agent may not start one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum SpawnRefusal {
    /// Its role does not grant starting agents, or the role asked grants
    /// more than its own does.
    Power { refusal: PowerRefusal },
    /// Onto a team other than its own: an agent adds to its own team only.
    OtherTeam,
    /// The team does not take the role asked, as its admission says.
    Refused { refusal: RoleRefusal },
    /// A role standing `asked`, asked by one whose own role stands `own` and
    /// does not lead: only a role that leads starts roles that stand
    /// elsewhere.
    OtherStanding { own: Standing, asked: Standing },
}

/// Why an agent may not control another agent, or a team.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum ControlRefusal {
    /// Its role does not grant managing agents.
    Power { refusal: PowerRefusal },
    /// On a team other than its own: an agent controls its own team only.
    OtherTeam,
}

/// The role on `seat`, when it grants managing agents. A seat the catalog
/// cannot account for holds no role, and grants nothing.
fn managing<'a>(roles: &'a [Role], seat: &Seat) -> Result<&'a Role, PowerRefusal> {
    let power = Capability::ManageAgents;
    seat_role(roles, seat).filter(|role| role.grants.may(power)).ok_or(PowerRefusal::MayNot { power })
}

/// Whether `manager` may control `team` and the agents on it: stop, start
/// again, close or type into one, suspend or disband the team. None when it
/// may. The person may control any. An agent needs a role that grants
/// managing agents, and controls its own team only, itself included. Judged
/// in that order.
pub fn judge_control(roles: &[Role], manager: Manager, team: &str) -> Option<ControlRefusal> {
    let Manager::Agent { seat, team: own } = manager else {
        return None;
    };
    match managing(roles, seat) {
        Err(refusal) => Some(ControlRefusal::Power { refusal }),
        Ok(_) => (team != own).then_some(ControlRefusal::OtherTeam),
    }
}

/// Whether `manager` may start an agent under the role `asked` — its id, or
/// an address — `onto` a team, by the role on its seat: none when it may.
/// The person starts any. An agent needs a role that grants starting
/// agents; it adds onto its own team only; the team must take the role
/// asked; one whose role does not lead asks only roles of its own standing
/// — a peer starts peers, and a working role cannot make a team headed by
/// another; and the role asked grants no more than its own. Judged in that
/// order, so a refusal names the first thing that stands in the way.
///
/// The role asked is read by the team's own admission, [`admit`] — so an
/// agent lands only a role this judge read, and a role it cannot read, one
/// the catalog had not made yet among them, is refused in the admission's
/// words, with the roles the team takes instead. The admission is asked
/// again where the agent lands; the two read the same.
pub fn judge_spawn(roles: &[Role], manager: Manager, onto: Onto, asked: &str) -> Option<SpawnRefusal> {
    let Manager::Agent { seat, team } = manager else {
        return None;
    };
    let own = match managing(roles, seat) {
        Ok(role) => role,
        Err(refusal) => return Some(SpawnRefusal::Power { refusal }),
    };
    let held = match onto {
        Onto::Team { team: target, .. } if target != team => return Some(SpawnRefusal::OtherTeam),
        Onto::Team { held, .. } => held,
        Onto::NewTeam => &[],
    };
    let at = match admit(roles, held, Some(asked)) {
        Admission::Admitted { seat } => seat,
        Admission::Refused { refusal } => return Some(SpawnRefusal::Refused { refusal }),
    };
    // A seat the admission takes holds a role the catalog accounts for.
    let Some(role) = seat_role(roles, &at) else {
        return Some(SpawnRefusal::Refused { refusal: refusal(roles, RoleRefused::Unknown, name_of(&at), held) });
    };
    if own.standing != Standing::Leads && role.standing != own.standing {
        return Some(SpawnRefusal::OtherStanding { own: own.standing, asked: role.standing });
    }
    own.grants.hand_on(&role.grants).err().map(|refusal| SpawnRefusal::Power { refusal })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::domain::catalog::merge;
    use crate::domain::file::read_entry;

    /// The built-ins, and four roles of the user's own, from their files:
    /// `docs-tools`, a repeatable working role whose id holds a dash of its
    /// own; `scribe`, a working role held once; `chief`, a head; and
    /// `deep-reviewer`, which implements the reviewer's pseudonym and runs
    /// the board.
    fn roles() -> Vec<Role> {
        let files = [
            ("docs-tools", r#"{"label":"Docs","summary":"writes","charter":["You WRITE."],"grants":["manageBoard"]}"#),
            ("scribe", r#"{"label":"Scribe","summary":"keeps notes","charter":["You NOTE."],"repeatable":false,"grants":["assignWork"]}"#),
            ("chief", r#"{"label":"Chief","summary":"runs it","charter":["You RUN it."],"standing":"leads","grants":["assignWork","manageBoard"]}"#),
            ("deep-reviewer", r#"{"label":"Deep","summary":"reads deeply","charter":["You READ."],"implements":"reviewer","grants":["manageBoard"]}"#),
        ];
        merge(&files.iter().map(|(id, json)| (id.to_string(), read_entry(json.as_bytes()))).collect::<BTreeMap<_, _>>()).roles
    }

    fn seats(list: &[&str]) -> Vec<Seat> {
        list.iter().map(|address| Seat::at(*address)).collect()
    }

    fn chief() -> Seat {
        Seat { address: "lead".into(), role_id: Some("chief".into()) }
    }

    /// `deep-reviewer` at the `ordinal`th reviewer's address.
    fn deep(ordinal: u64) -> Seat {
        Seat { address: format!("reviewer-{ordinal}"), role_id: Some("deep-reviewer".into()) }
    }

    #[test]
    fn a_seat_grants_what_the_role_on_it_grants_and_a_seat_nothing_accounts_for_grants_nothing() {
        use crate::domain::role::Capability::{AssignWork, CreateRoles, ManageBoard, ManageRoster, ManageAgents};
        let roles = roles();
        let grants = |seat: Seat| seat_grants(&roles, &seat).iter().collect::<Vec<_>>();
        let beside = |address: &str, role: &str| Seat { address: address.into(), role_id: Some(role.into()) };
        assert_eq!(grants(Seat::at("lead")), [AssignWork, ManageRoster, CreateRoles, ManageAgents, ManageBoard]);
        // The role on the place, not the one its address spells.
        assert_eq!(grants(chief()), [AssignWork, ManageBoard]);
        assert_eq!(grants(Seat::at("docs-tools-3")), [ManageBoard]);
        assert_eq!(grants(Seat::at("scribe")), [AssignWork]);
        assert_eq!(grants(Seat::at("peer-3")), [ManageBoard]);
        assert_eq!(grants(Seat::at("impl-1")), []);
        assert_eq!(grants(deep(2)), [ManageBoard], "the role on the address, not the built-in it spells");
        assert_eq!(grants(Seat::at("reviewer-2")), []);
        // A role lost, a role its place cannot hold, a form the role does
        // not take: no power, never the address's role in its stead.
        assert_eq!(grants(beside("lead", "gone")), []);
        assert_eq!(grants(beside("impl-2", "chief")), []);
        assert_eq!(grants(Seat::at("scribe-1")), []);
        assert_eq!(grants(Seat::at("gone-1")), []);
    }

    #[test]
    fn a_board_is_run_by_whoever_s_role_grants_it_the_head_first() {
        let roles = roles();
        let runners = |held: &[Seat]| board_runners(&roles, held).into_iter().map(|seat| seat.address).collect::<Vec<_>>();
        assert_eq!(runners(&seats(&["impl-1", "lead"])), ["lead"]);
        // The head after the others in the team: first all the same.
        assert_eq!(runners(&[Seat::at("docs-tools-1"), deep(1), Seat::at("lead")]), ["lead", "docs-tools-1", "reviewer-1"]);
        // A head of the user's own, by the role on its place.
        assert_eq!(runners(&[deep(1), chief()]), ["lead", "reviewer-1"]);
        // With no head, in the team's order.
        assert_eq!(runners(&seats(&["peer-2", "peer-1"])), ["peer-2", "peer-1"]);
        // Nobody: no role that grants it, or a role since gone.
        assert_eq!(runners(&seats(&["impl-1", "scribe"])), Vec::<String>::new());
        assert_eq!(runners(&[Seat { address: "lead".into(), role_id: Some("gone".into()) }]), Vec::<String>::new());
        assert_eq!(runners(&[]), Vec::<String>::new());
    }

    fn parsed(seat: Seat) -> Option<String> {
        let roles = roles();
        seat_role(&roles, &seat).map(|role| role.id.clone())
    }

    fn of(role: &str) -> Option<String> {
        Some(role.into())
    }

    fn admitted(seat: Seat) -> Admission {
        Admission::Admitted { seat }
    }

    fn why(admission: &Admission) -> Option<(RoleRefused, &str)> {
        match admission {
            Admission::Refused { refusal } => Some((refusal.why.clone(), refusal.address.as_str())),
            Admission::Admitted { .. } => None,
        }
    }

    fn misfit(problem: RosterProblem) -> RoleRefused {
        RoleRefused::Misfit { problem }
    }

    fn seat_refused(seating: &Seating) -> Option<(RoleRefused, &str)> {
        match seating {
            Seating::Refused { refusal } => Some((refusal.why.clone(), refusal.address.as_str())),
            Seating::Seated { .. } => None,
        }
    }

    #[test]
    fn an_address_names_its_role_however_it_was_typed() {
        assert_eq!(parsed(Seat::at(" Lead ")), of("lead"));
        assert_eq!(parsed(Seat::at("IMPL-2")), of("impl"));
        // As addresses were always read, so a roster kept from before
        // still reads.
        assert_eq!(parsed(Seat::at("impl -1")), of("impl"));
        assert_eq!(parsed(Seat::at("impl-01")), of("impl"));
        assert_eq!(parsed(Seat::at("impl-0")), of("impl"));
        assert_eq!(parsed(Seat::at("impl-99999999999999999999")), of("impl"), "a number of any length");
    }

    #[test]
    fn a_bare_id_is_a_singleton_s_address_only() {
        assert_eq!(parsed(Seat::at("lead")), of("lead"));
        assert_eq!(parsed(Seat::at("impl")), None, "impl-1 has one spelling");
        assert_eq!(parsed(Seat::at("lead-1")), None, "a singleton is never numbered");
    }

    #[test]
    fn an_address_the_catalog_cannot_account_for_names_nobody() {
        for address in ["", "wizard-1", "impl-", "-1", "impl-x", "impl-1a", "impl 1", "impl- 1", "\u{85}lead"] {
            assert_eq!(parsed(Seat::at(address)), None, "{address:?}");
        }
    }

    #[test]
    fn an_address_is_trimmed_of_the_blanks_the_page_trims() {
        for (address, role) in [("peer\n-1", "peer"), ("impl\u{FEFF}-1", "impl"), ("\u{FEFF}lead", "lead"), ("\u{A0}lead\t", "lead")] {
            assert_eq!(parsed(Seat::at(address)), of(role), "{address:?}");
        }
    }

    #[test]
    fn only_a_trailing_number_counts_so_an_id_may_hold_a_dash() {
        assert_eq!(parsed(Seat::at("docs-tools-3")), of("docs-tools"));
        assert_eq!(parsed(Seat::at("docs-tools")), None);
    }

    #[test]
    fn the_head_is_a_place_held_by_a_role_that_leads() {
        assert_eq!(parsed(chief()), of("chief"), "a head of one's own, at the head's address");
        assert_eq!(parsed(Seat { address: " LEAD ".into(), role_id: Some("Chief".into()) }), of("chief"));
        assert_eq!(parsed(Seat::at("chief")), None, "a role that leads is not held under its own id");
        assert_eq!(parsed(Seat::at("scribe")), of("scribe"), "a working role held once is, under its id");
        assert_eq!(parsed(Seat { address: "lead".into(), role_id: Some("scribe".into()) }), None, "the head holds a role that leads");
        assert_eq!(parsed(Seat { address: "lead".into(), role_id: Some("impl".into()) }), None);
        assert_eq!(parsed(Seat { address: "lead".into(), role_id: Some("gone".into()) }), None, "a role the catalog lost");
    }

    #[test]
    fn a_role_is_named_beside_an_address_of_its_pseudonym_that_spells_another() {
        assert_eq!(parsed(Seat { address: "impl-2".into(), role_id: Some("chief".into()) }), None);
        assert_eq!(parsed(Seat { address: "lead-2".into(), role_id: Some("chief".into()) }), None, "the head is never numbered");
        assert_eq!(parsed(Seat { address: "reviewer-2".into(), role_id: Some("impl".into()) }), None);
        // One spelling per seat: the role the address spells is never named
        // beside it as well.
        assert_eq!(parsed(Seat { address: "lead".into(), role_id: Some("lead".into()) }), None);
        assert_eq!(parsed(Seat { address: "impl-2".into(), role_id: Some("impl".into()) }), None);
    }

    #[test]
    fn a_role_that_implements_a_pseudonym_sits_at_it_numbered_as_it_is() {
        assert_eq!(parsed(deep(2)), of("deep-reviewer"));
        assert_eq!(parsed(Seat { address: " Reviewer-7 ".into(), role_id: Some(" Deep-Reviewer ".into()) }), of("deep-reviewer"));
        assert_eq!(parsed(Seat::at("reviewer-2")), of("reviewer"), "the address alone spells the built-in");
        // Never at an address of its own id: its pseudonym is the reviewer's.
        assert_eq!(parsed(Seat::at("deep-reviewer-1")), None);
        assert_eq!(parsed(Seat { address: "deep-reviewer-1".into(), role_id: Some("deep-reviewer".into()) }), None);
        assert_eq!(parsed(Seat { address: "reviewer".into(), role_id: Some("deep-reviewer".into()) }), None, "the reviewer's numbers its holders");
        assert_eq!(parsed(Seat { address: "impl-2".into(), role_id: Some("deep-reviewer".into()) }), None, "another pseudonym's address");
    }

    #[test]
    fn a_seat_read_as_text_names_its_role_without_the_catalog() {
        for (seat, id) in [(Seat::at("impl-2"), "impl"), (Seat::at("lead"), "lead"), (chief(), "chief"), (deep(2), "deep-reviewer"), (Seat::at("docs-tools-3"), "docs-tools"), (Seat::at("gone-1"), "gone")] {
            assert_eq!(named(&seat).id, id, "{seat:?}");
        }
    }

    #[test]
    fn a_repeatable_role_takes_its_first_free_number() {
        let roles = roles();
        let impl_ = role_by_id(&roles, "impl").unwrap();
        assert_eq!(mint(impl_, &seats(&[])), Some(Seat::at("impl-1")));
        assert_eq!(mint(impl_, &seats(&["impl-2", "lead"])), Some(Seat::at("impl-1")), "not the next after the highest");
        assert_eq!(mint(impl_, &seats(&[" IMPL-1 ", "impl-2"])), Some(Seat::at("impl-3")), "held as typed");
    }

    #[test]
    fn the_roles_of_one_pseudonym_number_their_holders_together() {
        // An address is one member, whichever role of the pseudonym is on it.
        let roles = roles();
        let deep_role = role_by_id(&roles, "deep-reviewer").unwrap();
        let reviewer = role_by_id(&roles, "reviewer").unwrap();
        assert_eq!(mint(deep_role, &seats(&["lead"])), Some(deep(1)), "named beside the reviewer's address");
        assert_eq!(mint(deep_role, &seats(&["lead", "reviewer-1"])), Some(deep(2)));
        assert_eq!(mint(reviewer, &[Seat::at("lead"), deep(1)]), Some(Seat::at("reviewer-2")));
        let team = [Seat::at("lead"), Seat::at("reviewer-1")];
        assert_eq!(admit(&roles, &team, Some("Deep-Reviewer")), admitted(deep(2)));
        assert_eq!(why(&admit(&roles, &team, Some("reviewer-1"))), Some((RoleRefused::Taken, "reviewer-1")));
        assert_eq!(roster_problem(&roles, &[Seat::at("lead"), Seat::at("reviewer-1"), deep(1)]), Some(RosterProblem::Repeated { address: "reviewer-1".into() }));
        assert_eq!(roster_problem(&roles, &[Seat::at("lead"), Seat::at("reviewer-1"), deep(2)]), None);
    }

    #[test]
    fn a_head_takes_the_head_s_place_and_a_singleton_its_id_while_they_are_free() {
        let roles = roles();
        let lead = role_by_id(&roles, "lead").unwrap();
        let chief_role = role_by_id(&roles, "chief").unwrap();
        assert_eq!(mint(lead, &seats(&["impl-1"])), Some(Seat::at("lead")));
        assert_eq!(mint(lead, &seats(&["Lead"])), None);
        assert_eq!(mint(chief_role, &seats(&[])), Some(chief()), "named beside the head's address");
        assert_eq!(mint(chief_role, &seats(&["lead"])), None, "never a second head");
    }

    #[test]
    fn a_roster_kept_under_other_spellings_reads_and_keeps_them() {
        // An address is its spelling: what the deck, the board and mail hold
        // a member by. `impl-1` and `impl-01` are two, as they were.
        let roles = roles();
        let kept = seats(&["lead", "impl -1", "impl-01", "impl-1"]);
        assert_eq!(roster_problem(&roles, &kept), None);
        assert_eq!(open_to(&roles, &kept)[0], OpenRole { role: "impl".into(), address: "impl-2".into() }, "and the team is joinable");
        assert_eq!(why(&admit(&roles, &kept, Some(" IMPL-01 "))), Some((RoleRefused::Taken, "impl-01")));
        assert_eq!(carry(&roles, &kept, &Seat::at("impl-01")), admitted(Seat::at("impl-2")));
    }

    #[test]
    fn a_team_is_empty_led_or_flat() {
        let roles = roles();
        for team in [&[][..], &["lead"], &["lead", "impl-1", "reviewer-1"], &["peer-1", "peer-2"]] {
            assert_eq!(roster_problem(&roles, &seats(team)), None, "{team:?}");
        }
        assert_eq!(roster_problem(&roles, &[chief(), Seat::at("impl-1")]), None, "led by a head of one's own");
    }

    #[test]
    fn a_team_has_one_head_whoever_holds_the_place() {
        let roles = roles();
        assert_eq!(roster_problem(&roles, &seats(&["lead", " LEAD"])), Some(RosterProblem::TwoHeads));
        assert_eq!(roster_problem(&roles, &[Seat::at("lead"), chief()]), Some(RosterProblem::TwoHeads));
        assert_eq!(roster_problem(&roles, &[chief(), Seat::at("impl-1"), chief()]), Some(RosterProblem::TwoHeads), "said before the repeat");
    }

    #[test]
    fn a_team_holds_no_address_twice_and_none_the_catalog_lacks() {
        let roles = roles();
        assert_eq!(roster_problem(&roles, &seats(&["lead", "impl-1", " IMPL-1"])), Some(RosterProblem::Repeated { address: " IMPL-1".into() }));
        assert_eq!(roster_problem(&roles, &seats(&["lead", "wizard-1"])), Some(RosterProblem::Unknown { name: "wizard-1".into() }));
        assert_eq!(roster_problem(&roles, &seats(&["wizard-1", "wizard-1"])), Some(RosterProblem::Unknown { name: "wizard-1".into() }), "said for the first it meets");
        let lost = Seat { address: "lead".into(), role_id: Some("gone".into()) };
        assert_eq!(roster_problem(&roles, &[lost, Seat::at("impl-1")]), Some(RosterProblem::Unknown { name: "gone".into() }), "a head whose role the catalog lost");
    }

    #[test]
    fn peers_stand_only_with_peers_and_working_roles_only_under_a_lead() {
        let roles = roles();
        assert_eq!(roster_problem(&roles, &seats(&["peer-1", "lead"])), Some(RosterProblem::Mixed));
        assert_eq!(roster_problem(&roles, &[Seat::at("peer-1"), chief()]), Some(RosterProblem::Mixed));
        assert_eq!(roster_problem(&roles, &seats(&["peer-1", "impl-1"])), Some(RosterProblem::Mixed));
        assert_eq!(roster_problem(&roles, &seats(&["impl-1", "reviewer-1"])), Some(RosterProblem::Leaderless));
    }

    #[test]
    fn an_empty_team_is_open_to_a_head_or_a_peer() {
        let roles = roles();
        let open = open_to(&roles, &[]);
        let lead = |role: &str| OpenRole { role: role.into(), address: "lead".into() };
        assert_eq!(open, [lead("lead"), OpenRole { role: "peer".into(), address: "peer-1".into() }, lead("chief")]);
    }

    #[test]
    fn a_led_team_is_open_to_its_working_roles_at_their_next_address() {
        let roles = roles();
        for head in [Seat::at("lead"), chief()] {
            let open = open_to(&roles, &[head, Seat::at("impl-1")]);
            let ids: Vec<&str> = open.iter().map(|open| open.role.as_str()).collect();
            assert_eq!(ids, ["impl", "reviewer", "tester", "analyst", "deep-reviewer", "docs-tools", "scribe"], "never a second head, never a peer");
            assert_eq!(open[0].address, "impl-2");
            let deep_open = open.iter().find(|open| open.role == "deep-reviewer").unwrap();
            assert_eq!(deep_open.address, "reviewer-1", "at its pseudonym's next address");
        }
    }

    #[test]
    fn a_flat_team_is_open_to_another_peer_and_a_team_it_cannot_read_to_none() {
        let roles = roles();
        assert_eq!(open_to(&roles, &seats(&["peer-1"])), [OpenRole { role: "peer".into(), address: "peer-2".into() }]);
        assert_eq!(open_to(&roles, &seats(&["lead", "gone-1"])), [], "a holder of a role the catalog lost");
    }

    #[test]
    fn an_address_asked_for_is_honoured_when_free_known_and_fitting() {
        let roles = roles();
        assert_eq!(admit(&roles, &seats(&["lead"]), Some("reviewer-1")), admitted(Seat::at("reviewer-1")));
        assert_eq!(admit(&roles, &seats(&[]), Some(" Lead ")), admitted(Seat::at("lead")), "written as an address is typed");
        assert_eq!(admit(&roles, &seats(&[]), Some("peer-2")), admitted(Seat::at("peer-2")));
    }

    #[test]
    fn a_role_asked_for_by_its_id_takes_its_place() {
        let roles = roles();
        assert_eq!(admit(&roles, &seats(&["lead", "impl-1"]), Some("Impl")), admitted(Seat::at("impl-2")));
        assert_eq!(admit(&roles, &seats(&[]), Some("peer")), admitted(Seat::at("peer-1")));
        assert_eq!(admit(&roles, &seats(&[]), Some("chief")), admitted(chief()), "a head of one's own sits at the head's address");
    }

    #[test]
    fn a_member_asked_for_is_refused_for_the_first_thing_it_fails() {
        let roles = roles();
        let lead = seats(&["lead"]);
        assert_eq!(why(&admit(&roles, &lead, None)), Some((RoleRefused::Missing, "")));
        assert_eq!(why(&admit(&roles, &lead, Some("  "))), Some((RoleRefused::Missing, "")), "blank is none");
        assert_eq!(why(&admit(&roles, &lead, Some("wizard-1"))), Some((RoleRefused::Unknown, "wizard-1")));
        assert_eq!(why(&admit(&roles, &seats(&["lead", "wizard-1"]), Some("wizard-1"))), Some((RoleRefused::Unknown, "wizard-1")), "not known before held");
        assert_eq!(why(&admit(&roles, &seats(&["lead", "impl-1"]), Some(" Impl-1 "))), Some((RoleRefused::Taken, "impl-1")), "never substituted");
        assert_eq!(why(&admit(&roles, &lead, Some("lead"))), Some((RoleRefused::Taken, "lead")));
        assert_eq!(why(&admit(&roles, &lead, Some("chief"))), Some((RoleRefused::Taken, "lead")), "the head's place is held");
        assert_eq!(why(&admit(&roles, &lead, Some("peer"))), Some((misfit(RosterProblem::Mixed), "peer-1")));
        assert_eq!(why(&admit(&roles, &seats(&[]), Some("impl-1"))), Some((misfit(RosterProblem::Leaderless), "impl-1")));
        assert_eq!(why(&admit(&roles, &seats(&["peer-1"]), Some("lead"))), Some((misfit(RosterProblem::Mixed), "lead")));
        let lost = [Seat { address: "lead".into(), role_id: Some("gone".into()) }];
        assert_eq!(why(&admit(&roles, &lost, Some("impl"))), Some((misfit(RosterProblem::Unknown { name: "gone".into() }), "impl-1")), "the misfit says why");
    }

    #[test]
    fn a_refusal_says_what_the_team_would_take_instead() {
        let roles = roles();
        let Admission::Refused { refusal } = admit(&roles, &seats(&["lead"]), None) else { panic!("admitted") };
        assert_eq!(refusal.open, open_to(&roles, &seats(&["lead"])));
        assert!(refusal.open.iter().any(|open| open.address == "impl-1") && !refusal.open.iter().any(|open| open.address == "lead"));
    }

    #[test]
    fn members_asked_together_are_judged_each_with_the_ones_before_it() {
        let roles = roles();
        let asks = [Some("lead".to_string()), Some("impl".to_string()), Some("impl".to_string())];
        assert_eq!(admit_all(&roles, &[], &asks), Seating::Seated { seats: seats(&["lead", "impl-1", "impl-2"]) });
        let refused = admit_all(&roles, &[], &[Some("impl".into()), Some("lead".into())]);
        assert_eq!(seat_refused(&refused), Some((misfit(RosterProblem::Leaderless), "impl-1")), "a working role first has no lead yet");
        let twice = admit_all(&roles, &[], &[Some("chief".into()), Some("lead".into())]);
        assert_eq!(seat_refused(&twice), Some((RoleRefused::Taken, "lead")));
        assert_eq!(admit_all(&roles, &seats(&["lead"]), &[]), Seating::Seated { seats: vec![] });
    }

    #[test]
    fn a_moved_member_keeps_its_seat_or_its_role_s_next_number() {
        let roles = roles();
        assert_eq!(carry(&roles, &seats(&["lead"]), &Seat::at("reviewer-2")), admitted(Seat::at("reviewer-2")));
        assert_eq!(carry(&roles, &seats(&["lead", "impl-1", "IMPL-2"]), &Seat::at("impl-1")), admitted(Seat::at("impl-3")));
        assert_eq!(carry(&roles, &[], &Seat::at("lead")), admitted(Seat::at("lead")), "a team the move mints");
        assert_eq!(carry(&roles, &[], &Seat::at(" Peer-2 ")), admitted(Seat::at("peer-2")));
        assert_eq!(carry(&roles, &[], &chief()), admitted(chief()), "a head brings the role it holds");
        assert_eq!(carry(&roles, &seats(&["lead"]), &deep(2)), admitted(deep(2)));
        assert_eq!(carry(&roles, &seats(&["lead", "reviewer-2"]), &deep(2)), admitted(deep(1)), "the pseudonym's next free number, with its role");
    }

    #[test]
    fn a_moved_member_whose_role_cannot_come_is_refused() {
        let roles = roles();
        assert_eq!(why(&carry(&roles, &seats(&["lead"]), &Seat::at("lead"))), Some((RoleRefused::Taken, "lead")));
        assert_eq!(why(&carry(&roles, &seats(&["lead"]), &chief())), Some((RoleRefused::Taken, "lead")));
        assert_eq!(why(&carry(&roles, &seats(&["lead"]), &Seat::at("peer-1"))), Some((misfit(RosterProblem::Mixed), "peer-1")));
        assert_eq!(why(&carry(&roles, &seats(&["peer-1"]), &Seat::at("impl-1"))), Some((misfit(RosterProblem::Mixed), "impl-1")));
        assert_eq!(why(&carry(&roles, &[], &Seat::at("impl-1"))), Some((misfit(RosterProblem::Leaderless), "impl-1")), "no lead to report to");
        assert_eq!(why(&carry(&roles, &[], &Seat::at("gone-1"))), Some((RoleRefused::Unknown, "gone-1")));
    }

    #[test]
    fn a_role_changed_to_the_one_it_holds_keeps_its_seat() {
        let roles = roles();
        let others = seats(&["lead", "impl-3"]);
        assert_eq!(reseat(&roles,&others, &Seat::at("impl-2"), "impl"), admitted(Seat::at("impl-2")), "not the first free number");
        assert_eq!(reseat(&roles,&others, &Seat::at("impl-2"), " IMPL-2 "), admitted(Seat::at("impl-2")));
        assert_eq!(reseat(&roles,&seats(&["impl-1"]), &chief(), "chief"), admitted(chief()));
        // As it is held, spelling and all: the board and mail match it exactly.
        assert_eq!(reseat(&roles,&others, &Seat::at("Impl-2"), "impl"), admitted(Seat::at("Impl-2")));
        let held = Seat { address: "Lead".into(), role_id: Some("Chief".into()) };
        assert_eq!(reseat(&roles,&seats(&["impl-1"]), &held, "chief"), admitted(held.clone()));
        // A seat another member holds too — a deck edited by hand — is not
        // kept under a number it never had.
        assert_eq!(why(&reseat(&roles,&seats(&["lead", "impl-2"]), &Seat::at("impl-2"), "impl")), Some((RoleRefused::Taken, "impl-2")));
    }

    #[test]
    fn a_role_changed_to_another_takes_its_place_and_the_head_keeps_the_head_s_address() {
        let roles = roles();
        let team = seats(&["impl-1"]);
        assert_eq!(reseat(&roles,&team, &Seat::at("lead"), "chief"), admitted(chief()), "the head of another role");
        assert_eq!(reseat(&roles,&team, &chief(), "lead"), admitted(Seat::at("lead")), "back to the built-in, nothing named beside");
        assert_eq!(reseat(&roles,&seats(&["lead"]), &Seat::at("impl-1"), "reviewer"), admitted(Seat::at("reviewer-1")));
        assert_eq!(why(&reseat(&roles,&seats(&["lead"]), &Seat::at("impl-1"), "chief")), Some((RoleRefused::Taken, "lead")), "never a second head");
        assert_eq!(why(&reseat(&roles,&team, &Seat::at("lead"), "reviewer")), Some((misfit(RosterProblem::Leaderless), "reviewer-1")));
    }

    #[test]
    fn a_role_changed_within_its_pseudonym_keeps_its_address() {
        // Its tasks and mail stay with it: the address is the member.
        let roles = roles();
        // The first free number is 1: a newcomer would take it.
        let others = seats(&["lead", "reviewer-3"]);
        assert_eq!(reseat(&roles, &others, &Seat::at("reviewer-2"), "deep-reviewer"), admitted(deep(2)), "not the first free number");
        assert_eq!(reseat(&roles, &others, &deep(2), "reviewer"), admitted(Seat::at("reviewer-2")), "back, nothing named beside");
        assert_eq!(reseat(&roles, &others, &Seat::at("Reviewer-2"), "deep-reviewer"), admitted(Seat { address: "Reviewer-2".into(), role_id: Some("deep-reviewer".into()) }), "spelling and all");
        // Another pseudonym's role is a newcomer's place.
        assert_eq!(reseat(&roles, &others, &deep(2), "impl"), admitted(Seat::at("impl-1")));
        assert_eq!(reseat(&roles, &others, &Seat::at("impl-2"), "deep-reviewer"), admitted(deep(1)));
        // The address is judged as it stands: one another member holds too
        // is not kept.
        assert_eq!(why(&reseat(&roles, &seats(&["lead", "reviewer-2"]), &Seat::at("reviewer-2"), "deep-reviewer")), Some((RoleRefused::Taken, "reviewer-2")));
    }

    /// What the page's own reading of a seat must agree with while it keeps
    /// one (mail, the briefing, the board's caller): a catalog, the head's
    /// address, and seats spelled every way that matters — a role named
    /// beside an address at the head and off it included — each with the
    /// role Rust reads on it, so the two readings cannot drift apart unseen.
    #[test]
    fn the_seat_examples_are_written_beside_the_exported_types() {
        let roles = roles();
        let typed = [
            "lead", " Lead ", "LEAD", "lead-1", "impl", "impl-1", "IMPL-2 ", "impl-01", "impl-0", "impl -1", "impl-99999999999999999999", "peer-3", "docs-tools",
            "docs-tools-3", "wizard-1", "gone-1", "", "impl-", "-1", "impl 1", "impl- 1", "peer\n-1", "impl\u{FEFF}-1", "\u{FEFF}lead", "\u{A0}lead\t",
            "\u{85}lead", "chief", "scribe", "scribe-1", "reviewer-2", "deep-reviewer-1", "deep-reviewer",
        ];
        let beside = |address: &str, role: &str| Seat { address: address.into(), role_id: Some(role.into()) };
        let seats: Vec<Seat> = typed
            .iter()
            .map(|address| Seat::at(*address))
            .chain([
                chief(),
                beside(" LEAD ", " Chief "),
                beside("lead", "lead"),
                beside("lead", "gone"),
                beside("lead", "impl"),
                beside("lead", "scribe"),
                beside("lead-2", "chief"),
                beside("impl-2", "chief"),
                beside("reviewer-2", "impl"),
                beside("impl-2", "impl"),
                deep(2),
                beside(" Reviewer-7 ", " Deep-Reviewer "),
                beside("reviewer", "deep-reviewer"),
                beside("deep-reviewer-1", "deep-reviewer"),
                beside("impl-2", "deep-reviewer"),
            ])
            .collect();
        let examples: Vec<serde_json::Value> = seats
            .iter()
            .map(|seat| {
                let known = seat_role(&roles, seat);
                serde_json::json!({
                    "seat": seat,
                    "role": known.map(|role| role.id.clone()),
                    "grants": seat_grants(&roles, seat),
                })
            })
            .collect();
        let text = format!(
            "// Written by the roles crate's test `the_seat_examples_are_written_beside_the_exported_types`. Do not edit.\n\nimport type {{ Grants }} from \"./Grants\";\nimport type {{ Role }} from \"./Role\";\nimport type {{ Seat }} from \"./Seat\";\n\n/** The catalog the examples are read against: the built-ins, a repeatable role whose id holds a dash and runs the board, a working role held once that hands out work, and a head of the user's own that does both. */\nexport const seatCatalog: Role[] = {};\n\n/** The address of a team's head. */\nexport const seatHead = {};\n\n/** Each seat as spelled, the role Rust reads on it and what that role grants — none for a seat the catalog cannot account for. */\nexport const seatExamples: {{ seat: Seat; role: string | null; grants: Grants }}[] = {};\n",
            serde_json::to_string_pretty(&roles).expect("json"),
            serde_json::to_string(HEAD).expect("json"),
            serde_json::to_string_pretty(&examples).expect("json")
        );
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("roles");
        let path = dir.join("seatExamples.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&path, text).expect("written");
        }
    }

    /// What the page's one spelling of a pseudonym's addresses must agree
    /// with while it keeps one (Settings shows them before and after a role
    /// is made): for each pseudonym, the first address [`mint`] gives an
    /// empty team and the second it gives beside that one — none for a
    /// pseudonym held once — so the two numberings cannot drift apart unseen.
    #[test]
    fn the_address_examples_are_written_beside_the_exported_types() {
        let roles = roles();
        let mut seen = Vec::new();
        let examples: Vec<serde_json::Value> = roles
            .iter()
            .filter(|role| {
                let first = !seen.contains(&role.pseudonym);
                seen.push(role.pseudonym.clone());
                first
            })
            .map(|role| {
                let first = mint(role, &[]).expect("an empty team holds nothing").address;
                let second = mint(role, &[Seat::at(first.clone())]).map(|seat| seat.address);
                serde_json::json!({ "pseudonym": role.pseudonym, "repeatable": role.repeatable, "first": first, "second": second })
            })
            .collect();
        let text = format!(
            "// Written by the roles crate's test `the_address_examples_are_written_beside_the_exported_types`. Do not edit.\n\n/** Each pseudonym of the seat examples' catalog, whether it numbers its holders, and the first two addresses Rust gives them — none second for one held once. */\nexport const addressExamples: {{ pseudonym: string; repeatable: boolean; first: string; second: string | null }}[] = {};\n",
            serde_json::to_string_pretty(&examples).expect("json")
        );
        let dir = std::path::PathBuf::from(std::env::var("TS_RS_EXPORT_DIR").expect("set by .cargo/config.toml")).join("roles");
        let path = dir.join("addressExamples.ts");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            std::fs::create_dir_all(&dir).expect("the folder");
            std::fs::write(&path, text).expect("written");
        }
    }

    /// The built-ins, and roles of the user's own that start agents or are
    /// asked for: `hand`, a working role that starts agents; `boss`, a head
    /// that grants nothing; `starter`, a head that only starts agents;
    /// `mate`, a peer that starts agents and runs the board; `elder`, one
    /// that also hands out work; and `chief`, a head that hands out work and
    /// runs the board.
    fn spawning() -> Vec<Role> {
        let files = [
            ("hand", r#"{"label":"Hand","summary":"helps","charter":["You HELP."],"grants":["manageAgents"]}"#),
            ("boss", r#"{"label":"Boss","summary":"heads it","charter":["You HEAD it."],"standing":"leads"}"#),
            ("starter", r#"{"label":"Starter","summary":"starts","charter":["You START."],"standing":"leads","grants":["manageAgents"]}"#),
            ("mate", r#"{"label":"Mate","summary":"shares","charter":["You SHARE."],"standing":"peer","grants":["manageAgents","manageBoard"]}"#),
            ("elder", r#"{"label":"Elder","summary":"guides","charter":["You GUIDE."],"standing":"peer","grants":["manageAgents","manageBoard","assignWork"]}"#),
            ("chief", r#"{"label":"Chief","summary":"runs it","charter":["You RUN it."],"standing":"leads","grants":["assignWork","manageBoard"]}"#),
        ];
        merge(&files.iter().map(|(id, json)| (id.to_string(), read_entry(json.as_bytes()))).collect::<BTreeMap<_, _>>()).roles
    }

    fn agent<'a>(seat: &'a Seat, team: &'a str) -> Manager<'a> {
        Manager::Agent { seat, team }
    }

    fn may_not(power: Capability) -> Option<SpawnRefusal> {
        Some(SpawnRefusal::Power { refusal: PowerRefusal::MayNot { power } })
    }

    fn beyond_own(excess: &[Capability]) -> Option<SpawnRefusal> {
        Some(SpawnRefusal::Power { refusal: PowerRefusal::BeyondOwn { excess: excess.iter().copied().collect() } })
    }

    fn other_standing(own: Standing, asked: Standing) -> Option<SpawnRefusal> {
        Some(SpawnRefusal::OtherStanding { own, asked })
    }

    fn on<'a>(team: &'a str, held: &'a [Seat]) -> Onto<'a> {
        Onto::Team { team, held }
    }

    /// `team-1` led by the built-in lead, with a hand and a working role on
    /// it; a flat one of a peer; and one headed by `starter`.
    fn led() -> Vec<Seat> {
        seats(&["lead", "hand-1", "impl-1"])
    }

    fn flat() -> Vec<Seat> {
        seats(&["peer-1"])
    }

    fn starter() -> Seat {
        Seat { address: "lead".into(), role_id: Some("starter".into()) }
    }

    /// What the team's admission says of `asked` onto `held`, as the judge
    /// answers it.
    fn admitting(roles: &[Role], held: &[Seat], asked: &str) -> Option<SpawnRefusal> {
        match admit(roles, held, Some(asked)) {
            Admission::Admitted { .. } => None,
            Admission::Refused { refusal } => Some(SpawnRefusal::Refused { refusal }),
        }
    }

    #[test]
    fn the_person_starts_any_agent_anywhere() {
        let roles = spawning();
        for asked in ["lead", "elder", "chief", "impl", "gone", ""] {
            assert_eq!(judge_spawn(&roles, Manager::Person, on("team-2", &led()), asked), None, "{asked}");
            assert_eq!(judge_spawn(&roles, Manager::Person, Onto::NewTeam, asked), None, "{asked}");
        }
    }

    #[test]
    fn an_agent_starts_one_only_with_a_role_that_grants_it() {
        let roles = spawning();
        let lost = Seat { address: "lead".into(), role_id: Some("gone".into()) };
        for seat in [Seat::at("impl-1"), Seat::at("reviewer-1"), Seat::at("peer-1"), chief(), lost] {
            assert_eq!(judge_spawn(&roles, agent(&seat, "team-1"), on("team-1", &led()), "impl"), may_not(Capability::ManageAgents), "{seat:?}");
            assert_eq!(judge_spawn(&roles, agent(&seat, "team-1"), Onto::NewTeam, "lead"), may_not(Capability::ManageAgents), "{seat:?}");
        }
        // Each of these may: what stands in its way, if anything, is
        // something else.
        use Capability::{AssignWork, CreateRoles, ManageBoard, ManageRoster};
        assert_eq!(judge_spawn(&roles, agent(&Seat::at("lead"), "team-1"), Onto::NewTeam, "lead"), None);
        assert_eq!(judge_spawn(&roles, agent(&Seat::at("mate-1"), "team-1"), Onto::NewTeam, "lead"), other_standing(Standing::Peer, Standing::Leads));
        assert_eq!(judge_spawn(&roles, agent(&Seat::at("hand-2"), "team-1"), Onto::NewTeam, "lead"), other_standing(Standing::Reports, Standing::Leads));
        assert_eq!(judge_spawn(&roles, agent(&starter(), "team-1"), Onto::NewTeam, "lead"), beyond_own(&[AssignWork, ManageRoster, CreateRoles, ManageBoard]));
    }

    #[test]
    fn an_agent_controls_its_own_team_only_and_with_a_role_that_grants_it() {
        let roles = spawning();
        let lost = Seat { address: "lead".into(), role_id: Some("gone".into()) };
        let power = PowerRefusal::MayNot { power: Capability::ManageAgents };
        for seat in [Seat::at("impl-1"), Seat::at("reviewer-1"), Seat::at("peer-1"), chief(), lost] {
            for team in ["team-1", "team-2"] {
                assert_eq!(judge_control(&roles, agent(&seat, "team-1"), team), Some(ControlRefusal::Power { refusal: power.clone() }), "{seat:?} {team}");
            }
        }
        for seat in [Seat::at("lead"), Seat::at("hand-1"), Seat::at("mate-1"), starter()] {
            assert_eq!(judge_control(&roles, agent(&seat, "team-1"), "team-1"), None, "{seat:?}");
            assert_eq!(judge_control(&roles, agent(&seat, "team-1"), "team-2"), Some(ControlRefusal::OtherTeam), "{seat:?}");
        }
        assert_eq!(judge_control(&roles, Manager::Person, "team-2"), None);
    }

    #[test]
    fn an_agent_adds_onto_its_own_team_only_and_makes_new_ones() {
        let roles = spawning();
        let lead = Seat::at("lead");
        assert_eq!(judge_spawn(&roles, agent(&lead, "team-1"), on("team-2", &led()), "impl"), Some(SpawnRefusal::OtherTeam));
        assert_eq!(judge_spawn(&roles, agent(&lead, "team-1"), on("team-1", &led()), "impl"), None);
        assert_eq!(judge_spawn(&roles, agent(&lead, "team-1"), Onto::NewTeam, "lead"), None);
    }

    #[test]
    fn a_role_that_does_not_lead_asks_only_roles_that_stand_as_it_does() {
        let roles = spawning();
        let hand = Seat::at("hand-1");
        let mate = Seat::at("mate-1");
        // A working role that starts agents cannot make a team headed by a
        // role granting nothing — nor a flat one.
        assert_eq!(judge_spawn(&roles, agent(&hand, "team-1"), Onto::NewTeam, "boss"), other_standing(Standing::Reports, Standing::Leads));
        assert_eq!(judge_spawn(&roles, agent(&hand, "team-1"), Onto::NewTeam, "peer-2"), other_standing(Standing::Reports, Standing::Peer), "an address names its role");
        assert_eq!(judge_spawn(&roles, agent(&hand, "team-1"), on("team-1", &led()), "impl"), None);
        // A peer starts peers, never a head.
        assert_eq!(judge_spawn(&roles, agent(&mate, "team-1"), Onto::NewTeam, "lead"), other_standing(Standing::Peer, Standing::Leads));
        assert_eq!(judge_spawn(&roles, agent(&mate, "team-1"), on("team-1", &flat()), " Peer "), None, "a role as it is typed");
        // A role that leads asks any standing its grants reach.
        let headed = [starter()];
        assert_eq!(judge_spawn(&roles, agent(&starter(), "team-1"), Onto::NewTeam, "boss"), None);
        for asked in ["impl", "hand"] {
            assert_eq!(judge_spawn(&roles, agent(&starter(), "team-1"), on("team-1", &headed), asked), None, "{asked}");
        }
        assert_eq!(judge_spawn(&roles, agent(&Seat::at("lead"), "team-1"), Onto::NewTeam, "peer"), None);
    }

    #[test]
    fn the_role_asked_grants_no_more_than_the_askers_own() {
        use Capability::{AssignWork, CreateRoles, ManageBoard, ManageRoster};
        let roles = spawning();
        let mate = Seat::at("mate-1");
        // What is beyond is named, and only that.
        assert_eq!(judge_spawn(&roles, agent(&mate, "team-1"), on("team-1", &flat()), "elder"), beyond_own(&[AssignWork]));
        assert_eq!(judge_spawn(&roles, agent(&starter(), "team-1"), Onto::NewTeam, "chief"), beyond_own(&[AssignWork, ManageBoard]));
        assert_eq!(judge_spawn(&roles, agent(&starter(), "team-1"), Onto::NewTeam, "lead"), beyond_own(&[AssignWork, ManageRoster, CreateRoles, ManageBoard]));
        assert_eq!(judge_spawn(&roles, agent(&starter(), "team-1"), Onto::NewTeam, "starter"), None, "its own grants, no more");
        let lead = Seat::at("lead");
        assert_eq!(judge_spawn(&roles, agent(&lead, "team-1"), Onto::NewTeam, "elder"), None);
    }

    #[test]
    fn the_first_thing_in_the_way_is_the_one_named() {
        use Capability::AssignWork;
        let roles = spawning();
        let impl1 = Seat::at("impl-1");
        let hand = Seat::at("hand-1");
        let mate = Seat::at("mate-1");
        // The power before the team; the team before the role asked; the
        // team's admission before the standing; the standing before what
        // the role would hand on.
        assert_eq!(judge_spawn(&roles, agent(&impl1, "team-1"), on("team-2", &led()), "gone"), may_not(Capability::ManageAgents));
        assert_eq!(judge_spawn(&roles, agent(&hand, "team-1"), on("team-2", &led()), "gone"), Some(SpawnRefusal::OtherTeam));
        assert_eq!(judge_spawn(&roles, agent(&hand, "team-1"), on("team-1", &led()), "lead"), admitting(&roles, &led(), "lead"), "a second head");
        assert_eq!(judge_spawn(&roles, agent(&hand, "team-1"), Onto::NewTeam, "lead"), other_standing(Standing::Reports, Standing::Leads));
        assert_eq!(judge_spawn(&roles, agent(&mate, "team-1"), on("team-1", &flat()), "elder"), beyond_own(&[AssignWork]));
    }

    #[test]
    fn a_role_the_judge_cannot_read_is_refused_in_the_admissions_words() {
        let roles = spawning();
        let mate = Seat::at("mate-1");
        // Not passed on to be refused later: a role made in between would
        // then land unjudged.
        for asked in ["gone", "lead-2", "elder-x", ""] {
            let said = judge_spawn(&roles, agent(&mate, "team-1"), on("team-1", &flat()), asked);
            assert!(matches!(said, Some(SpawnRefusal::Refused { .. })), "{asked:?}");
            assert_eq!(said, admitting(&roles, &flat(), asked), "{asked:?}");
        }
        assert_eq!(judge_spawn(&roles, agent(&mate, "team-1"), Onto::NewTeam, "gone"), admitting(&roles, &[], "gone"), "a new team holds nobody");
    }

    #[test]
    fn the_judge_reads_the_role_asked_as_the_admission_does() {
        // For one whose powers reach every role, the judge says exactly what
        // the admission says: one reading of the role asked, not two.
        let roles = spawning();
        let lead = Seat::at("lead");
        let headed = [starter()];
        for held in [led(), flat(), headed.to_vec(), Vec::new()] {
            for asked in ["impl", "impl-3", " IMPL ", "lead", "chief", "boss", "peer", "peer-1", "hand", "elder", "starter", "gone", "lead-2", "", "reviewer", "reviewer-2"] {
                let judged = judge_spawn(&roles, agent(&lead, "team-1"), on("team-1", &held), asked);
                if let Some(refused @ SpawnRefusal::Refused { .. }) = &judged {
                    assert_eq!(Some(refused.clone()), admitting(&roles, &held, asked), "{held:?} {asked:?}");
                } else {
                    assert_eq!(judged, None, "{held:?} {asked:?}");
                    assert_eq!(admitting(&roles, &held, asked), None, "{held:?} {asked:?}");
                }
            }
        }
    }

    /// The built-ins, and roles of the user's own a role change meets:
    /// `keeper`, a head that changes roles and nothing else; `warden`, a
    /// working role that does the same; `tool`, a working role that runs
    /// the board; and `chief`, a head that hands out work and runs the
    /// board.
    fn re_roling() -> Vec<Role> {
        let files = [
            ("keeper", r#"{"label":"Keeper","summary":"keeps it","charter":["You KEEP it."],"standing":"leads","grants":["manageRoster"]}"#),
            ("warden", r#"{"label":"Warden","summary":"guards it","charter":["You GUARD it."],"grants":["manageRoster"]}"#),
            ("tool", r#"{"label":"Tool","summary":"tools","charter":["You TOOL."],"grants":["manageBoard"]}"#),
            ("chief", r#"{"label":"Chief","summary":"runs it","charter":["You RUN it."],"standing":"leads","grants":["assignWork","manageBoard"]}"#),
        ];
        merge(&files.iter().map(|(id, json)| (id.to_string(), read_entry(json.as_bytes()))).collect::<BTreeMap<_, _>>()).roles
    }

    fn keeper() -> Seat {
        Seat { address: "lead".into(), role_id: Some("keeper".into()) }
    }

    fn power(refusal: PowerRefusal) -> Reassignment {
        Reassignment::Power { refusal }
    }

    #[test]
    fn a_role_is_changed_only_by_one_whose_role_grants_it() {
        let roles = re_roling();
        let may_not = power(PowerRefusal::MayNot { power: Capability::ManageRoster });
        let others = seats(&["lead"]);
        for caller in [Seat::at("impl-1"), chief(), Seat::at("peer-1"), Seat { address: "lead".into(), role_id: Some("gone".into()) }] {
            assert_eq!(reassign(&roles, &caller, &others, &Seat::at("impl-1"), "reviewer"), may_not, "{caller:?}");
        }
        for caller in [Seat::at("lead"), keeper()] {
            assert_eq!(reassign(&roles, &caller, &others, &Seat::at("impl-1"), "reviewer"), Reassignment::Admitted { seat: Seat::at("reviewer-1") }, "{caller:?}");
        }
    }

    #[test]
    fn the_role_the_seat_would_hold_grants_no_more_than_the_callers_own() {
        use Capability::{AssignWork, CreateRoles, ManageBoard, ManageAgents};
        let roles = re_roling();
        let team = [keeper()];
        // What is beyond is named, and only that.
        assert_eq!(reassign(&roles, &keeper(), &team, &Seat::at("impl-1"), "tool"), power(PowerRefusal::BeyondOwn { excess: [ManageBoard].into_iter().collect() }));
        assert_eq!(reassign(&roles, &Seat::at("lead"), &seats(&["lead"]), &Seat::at("impl-1"), "tool"), Reassignment::Admitted { seat: Seat::at("tool-1") });
        // Bound by the role the seat holds, not the one its address spells:
        // the head made `chief` hands on chief's two powers, not the lead's
        // five.
        assert_eq!(
            reassign(&roles, &Seat::at("warden-1"), &seats(&["warden-1"]), &Seat::at("lead"), "chief"),
            power(PowerRefusal::BeyondOwn { excess: [AssignWork, ManageBoard].into_iter().collect() })
        );
        // Its own seat as well: a head that only changes roles cannot make
        // itself the lead.
        assert_eq!(
            reassign(&roles, &keeper(), &seats(&["impl-1"]), &keeper(), "lead"),
            power(PowerRefusal::BeyondOwn { excess: [AssignWork, CreateRoles, ManageAgents, ManageBoard].into_iter().collect() })
        );
    }

    #[test]
    fn a_role_change_names_the_first_thing_in_the_way() {
        let roles = re_roling();
        // The power before the seat: a role the catalog does not know is
        // not what stops one that may change no role.
        assert_eq!(reassign(&roles, &Seat::at("impl-1"), &seats(&["lead"]), &Seat::at("impl-2"), "gone"), power(PowerRefusal::MayNot { power: Capability::ManageRoster }));
        // The seat before what it hands on: a second head is no seat, even
        // one beyond the caller's own.
        let Reassignment::Refused { refusal } = reassign(&roles, &keeper(), &[keeper()], &Seat::at("impl-1"), "chief") else { panic!("not refused by the team") };
        assert_eq!((refusal.why, refusal.address.as_str()), (RoleRefused::Taken, "lead"));
    }

    #[test]
    fn a_role_change_crosses_as_its_kind_and_data() {
        assert_eq!(
            serde_json::to_value(power(PowerRefusal::MayNot { power: Capability::ManageRoster })).unwrap(),
            serde_json::json!({ "kind": "power", "refusal": { "kind": "mayNot", "power": "manageRoster" } })
        );
        assert_eq!(serde_json::to_value(Reassignment::Admitted { seat: Seat::at("impl-1") }).unwrap(), serde_json::json!({ "kind": "admitted", "seat": { "address": "impl-1", "roleId": null } }));
    }

    #[test]
    fn a_spawn_refusal_crosses_as_its_kind_and_data() {
        assert_eq!(
            serde_json::to_value(may_not(Capability::ManageAgents)).unwrap(),
            serde_json::json!({ "kind": "power", "refusal": { "kind": "mayNot", "power": "manageAgents" } })
        );
        assert_eq!(serde_json::to_value(SpawnRefusal::OtherTeam).unwrap(), serde_json::json!({ "kind": "otherTeam" }));
        assert_eq!(
            serde_json::to_value(other_standing(Standing::Reports, Standing::Leads)).unwrap(),
            serde_json::json!({ "kind": "otherStanding", "own": "reports", "asked": "leads" })
        );
    }
}
