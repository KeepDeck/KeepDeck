//! What the page feeds the arrangement, as the page says it, and what the
//! feed door answers. The page tells each member of a team by its seat; who
//! of them leads is the roles' to say, never the page's or the machine's:
//! the glue asks the roles of each seat as it hands the members to the
//! machine, which knows no seats.

use keepdeck_arrangement::domain::chrome::Chrome;
use keepdeck_arrangement::domain::machine::{self, Arrival, Member, Roster};
use keepdeck_lifecycle_api::{Load, PaneId, TeamId};
use keepdeck_roles::domain::roster::{at_head, Seat};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use ts_rs::TS;

/// A message the page feeds the arrangement.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Feed {
    /// The page's chrome, as its cascade holds it.
    Chrome { chrome: Chrome },
    /// The page's deck as it `loaded`: every team's members.
    Deck {
        loaded: Load,
        rosters: Vec<PageRoster>,
    },
    /// A team's members now; none — the team is gone.
    Roster(PageRoster),
    /// The fork `pane` lands in `team` after its source `after`.
    Arrived {
        team: TeamId,
        pane: PaneId,
        #[ts(as = "PaneId")]
        after: Source,
    },
}

/// The source a fork's arrival names, read as a pane's id: none when it is
/// not one — a landing another build wrote, or one edited by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source(pub Option<PaneId>);

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let named = Value::deserialize(deserializer)?;
        Ok(Source(named.as_str().and_then(PaneId::parse)))
    }
}

/// A team's members, in the deck's order, as the page holds them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct PageRoster {
    pub team: TeamId,
    pub members: Vec<PageMember>,
}

/// A member as the page holds it: its pane, and where it sits.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[ts(export, export_to = "arrangement/")]
pub struct PageMember {
    pub pane: PaneId,
    pub seat: Seat,
}

/// The feed door's answer: the number of a message fed — the machine took
/// it once its snapshot's `seen` reaches it (`Numbered`) — or how a fork's
/// arrival went (`Arrived`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "arrangement/")]
pub enum Fed {
    Numbered {
        #[ts(type = "number")]
        n: u64,
    },
    Arrived {
        arrival: Arrival,
    },
}

/// The page's message as the machine takes it.
pub(super) enum Message {
    /// Numbered and fed.
    Fed(machine::Feed),
    /// A fork's arrival, answered once it is on disk, or why not.
    Arrived {
        team: TeamId,
        pane: PaneId,
        after: Option<PaneId>,
    },
}

impl Feed {
    /// What the machine takes of the page's message: each member told
    /// whether it leads, by the roles.
    pub(super) fn message(self) -> Message {
        match self {
            Feed::Chrome { chrome } => Message::Fed(machine::Feed::Chrome { chrome }),
            Feed::Deck { loaded, rosters } => Message::Fed(machine::Feed::Deck {
                loaded,
                rosters: rosters.into_iter().map(PageRoster::roster).collect(),
            }),
            Feed::Roster(roster) => Message::Fed(machine::Feed::Roster(roster.roster())),
            Feed::Arrived { team, pane, after } => Message::Arrived {
                team,
                pane,
                after: after.0,
            },
        }
    }
}

impl PageRoster {
    /// The team's members as the machine holds them: the lead the member
    /// whose seat is the head's place.
    fn roster(self) -> Roster {
        Roster {
            team: self.team,
            members: self
                .members
                .into_iter()
                .map(|member| Member {
                    pane: member.pane,
                    lead: at_head(&member.seat),
                })
                .collect(),
        }
    }
}
