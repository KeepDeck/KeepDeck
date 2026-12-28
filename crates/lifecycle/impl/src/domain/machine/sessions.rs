//! Open terminals are visited by the machine. Confirmed exits are looked
//! up by id, but never participate in a sweep of running processes.
//! Persistent trees share their roots on state clone and equality. An
//! exit copies only the changed paths, even with an older state in use.

use super::{PaneId, Session, SessionId, SessionState};
use rpds::{RedBlackTreeMapSync, RedBlackTreeSetSync};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sessions {
    open: BTreeMap<SessionId, Session>,
    // Includes unconfirmed sessions until a confirmed exit.
    by_pane: BTreeMap<PaneId, BTreeSet<SessionId>>,
    ended: RedBlackTreeMapSync<SessionId, Session>,
    ended_panes: RedBlackTreeSetSync<PaneId>,
}

impl Sessions {
    pub fn get(&self, id: &SessionId) -> Option<&Session> {
        self.open.get(id).or_else(|| self.ended.get(id))
    }

    pub(super) fn latest(&self) -> Option<SessionId> {
        self.open.last_key_value().map(|(&id, _)| id).max(self.ended.last().map(|(&id, _)| id))
    }

    pub(super) fn on(&self, pane: PaneId) -> Option<&BTreeSet<SessionId>> {
        self.by_pane.get(&pane)
    }

    /// At least one terminal for this pane has a confirmed exit.
    pub fn had_exit(&self, pane: PaneId) -> bool {
        self.ended_panes.contains(&pane)
    }

    pub(super) fn open(&self) -> &BTreeMap<SessionId, Session> {
        &self.open
    }

    pub(super) fn unconfirm(&mut self, id: SessionId) {
        if let Some(row) = self.open.get_mut(&id) {
            row.unconfirm();
        }
    }

    pub(super) fn lost_watcher(&mut self) {
        for row in self.open.values_mut() {
            row.unconfirm();
        }
    }

    /// The caller has already checked that the id is new, before
    /// consuming the attempt the terminal claims.
    pub(super) fn insert(&mut self, id: SessionId, row: Session) {
        if row.ended() {
            if let Some(pane) = row.owner.pane() {
                self.ended_panes.insert_mut(pane);
            }
            self.ended.insert_mut(id, row);
        } else {
            if let Some(pane) = row.owner.pane() {
                self.by_pane.entry(pane).or_default().insert(id);
            }
            self.open.insert(id, row);
        }
    }

    pub(super) fn end(&mut self, id: SessionId) {
        let Some(mut row) = self.open.remove(&id) else { return };
        if let Some(pane) = row.owner.pane() {
            let ids = self.by_pane.get_mut(&pane).expect("open pane indexed");
            ids.remove(&id);
            if ids.is_empty() {
                self.by_pane.remove(&pane);
            }
        }
        row.state = SessionState::Ended;
        self.insert(id, row);
    }
}

impl std::ops::Index<&SessionId> for Sessions {
    type Output = Session;

    fn index(&self, id: &SessionId) -> &Session {
        self.get(id).expect("known terminal")
    }
}

// Keep the original ordered map on the wire. Rebuild derived indices
// from it, including when reading a state with a separate open_by_pane.
impl Serialize for Sessions {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.open.iter().chain(self.ended.iter()).collect::<BTreeMap<_, _>>().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Sessions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut sessions = Self::default();
        for (id, row) in BTreeMap::<SessionId, Session>::deserialize(deserializer)? {
            sessions.insert(id, row);
        }
        Ok(sessions)
    }
}
