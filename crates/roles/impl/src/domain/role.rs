//! What a role IS, as opposed to what it is called.
//!
//! A role carries a charter: what its holder does, and what it does not. The
//! holder is told its own; everyone else is told the one-line summary, so a
//! teammate knows what may be asked of whom. The rules read a role's
//! standing, never its id — that is what lets a catalog hold roles the
//! built-ins never heard of.

/// Where a role stands in its team's hierarchy — the one property the rules
/// read. A team's shape is judged by how many members lead it, and a `task`
/// is taken only from one that does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Answers for the team and hands out the work; a team holds at most one.
    Leads,
    /// Works under a lead, so it cannot stand on a team that has none.
    Reports,
    /// An equal among equals: nobody assigns, nobody outranks. Stands only
    /// with other peers — a flat team.
    Peer,
}

/// The standings a role of the user's own may take: a team's lead stays the
/// built-in one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnStanding {
    Reports,
    Peer,
}

impl From<OwnStanding> for Standing {
    fn from(standing: OwnStanding) -> Standing {
        match standing {
            OwnStanding::Reports => Standing::Reports,
            OwnStanding::Peer => Standing::Peer,
        }
    }
}

/// What a role says: how a person picks it, the line every other member is
/// told, and the charter its holder is told — one paragraph per entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleTexts {
    pub label: String,
    pub summary: String,
    pub charter: Vec<String>,
}

impl RoleTexts {
    /// The texts with the whitespace around each one gone — how a file is
    /// read and how a write is taken, so the two cannot differ by a space.
    pub fn tidied(&self) -> RoleTexts {
        RoleTexts {
            label: self.label.trim().to_string(),
            summary: self.summary.trim().to_string(),
            charter: self.charter.iter().map(|line| line.trim().to_string()).collect(),
        }
    }
}

/// What a role of the user's own is, beside what it says: whether a team may
/// hold more than one, and where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub repeatable: bool,
    pub standing: OwnStanding,
}

impl Shape {
    /// A role file that says neither: a repeatable working role, the
    /// commonest kind.
    pub const DEFAULT: Shape = Shape { repeatable: true, standing: OwnStanding::Reports };
}

/// Where a role of the catalog comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A built-in, as KeepDeck ships it.
    BuiltIn,
    /// A built-in whose texts a role file rewrites.
    Edited,
    /// A role of the user's own.
    Own,
}

/// One role a team member can hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// The address teammates type, and the catalog's key. A repeatable role
    /// numbers its holders (`impl-1`), a singleton stands alone (`lead`).
    pub id: String,
    pub texts: RoleTexts,
    pub repeatable: bool,
    pub standing: Standing,
    pub origin: Origin,
}
