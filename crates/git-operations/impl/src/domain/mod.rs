//! One selected checkout per activation. The lifecycle link supplies whole
//! snapshots, including at the two ends of every disk request.

pub mod wire;

use keepdeck_fsm::{stay, to, Next, Owed};
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots};
use wire::{GitExtent, GitFailure, GitScope, GitSnapshot, GitTarget};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roots {
    pub version: u64,
    pub live: LiveRoots,
}

impl Roots {
    fn resolve(&self, target: &GitTarget) -> Option<&LiveDirectory> {
        let ws = self.live.0.get(&target.workspace)?;
        if ws.instance != target.instance || ws.directory.assigned_at != target.assigned_at {
            return None;
        }
        match &target.team {
            None => Some(&ws.directory),
            Some(team) => ws
                .teams
                .get(&team.id)
                .filter(|at| at.assigned_at == team.assigned_at),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Selection {
    key: String,
    target: GitTarget,
    generation: u64,
    pending: Option<u64>,
    extent: Option<GitExtent>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct State {
    owner: Option<String>,
    last_selection: u64,
    roots: Roots,
    selected: Option<Selection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Observed {
    Selected(GitScope),
    Snapshot(Box<GitSnapshot>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Open(String),
    Snapshot { include_shared: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Bound(String),
    Revoke(Option<String>),
    Roots(Roots),
    Discover {
        selection: u64,
        ask: u64,
        owner: String,
        key: String,
        target: GitTarget,
        roots: Roots,
    },
    Snapshot {
        ask: u64,
        owner: String,
        key: String,
        roots: Roots,
    },
    Observed {
        ask: u64,
        key: String,
        roots: Roots,
        result: Reply,
    },
}

pub(crate) type Reply = Result<Observed, GitFailure>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Probe { ask: u64, key: String, read: Read },
    Release(String),
    Answer(u64, Reply),
}

impl State {
    pub(crate) fn new(roots: Roots) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    fn clear(&mut self, effects: &mut Vec<Effect>) {
        if let Some(old) = self.selected.take() {
            if let Some(ask) = old.pending {
                effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
            }
            effects.push(Effect::Release(old.key));
        }
    }

    fn observe(&mut self, roots: Roots, effects: &mut Vec<Effect>) {
        if roots.version <= self.roots.version {
            return;
        }
        self.roots = roots;
        if let Some(selected) = &self.selected {
            if self.roots.resolve(&selected.target).map(|d| d.generation)
                != Some(selected.generation)
            {
                self.clear(effects);
            }
        }
    }

    fn step(&mut self, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Bound(owner) => {
                self.clear(effects);
                self.owner = Some(owner);
                self.last_selection = 0;
            }
            Event::Revoke(owner) => {
                if owner.is_none() || self.owner == owner {
                    self.clear(effects);
                    self.owner = None;
                }
            }
            Event::Roots(roots) => self.observe(roots, effects),
            Event::Discover {
                selection,
                ask,
                owner,
                key,
                target,
                roots,
            } => {
                // A watch update can overtake the request between sampling
                // the lifecycle and enqueuing the event. Require the same
                // attachment at both points, even when its path is unchanged.
                let sampled = roots.resolve(&target).map(|d| d.generation);
                self.observe(roots, effects);
                if self.owner.as_ref() != Some(&owner) || selection <= self.last_selection {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                }
                self.last_selection = selection;
                self.clear(effects);
                let Some(at) = self
                    .roots
                    .resolve(&target)
                    .filter(|d| Some(d.generation) == sampled)
                else {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                };
                self.selected = Some(Selection {
                    key: key.clone(),
                    target,
                    generation: at.generation,
                    pending: Some(ask),
                    extent: None,
                });
                effects.push(Effect::Probe {
                    ask,
                    key,
                    read: Read::Open(at.cwd.clone()),
                });
            }
            Event::Snapshot {
                ask,
                owner,
                key,
                roots,
            } => {
                self.observe(roots, effects);
                let Some(current) = self
                    .selected
                    .as_mut()
                    .filter(|s| s.key == key && self.owner.as_ref() == Some(&owner))
                else {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Revoked)));
                    return;
                };
                if current.pending.is_some() {
                    effects.push(Effect::Answer(ask, Err(GitFailure::Busy)));
                    return;
                }
                current.pending = Some(ask);
                effects.push(Effect::Probe {
                    ask,
                    key,
                    read: Read::Snapshot {
                        include_shared: current.extent == Some(GitExtent::Checkout),
                    },
                });
            }
            Event::Observed {
                ask,
                key,
                roots,
                result,
            } => {
                self.observe(roots, effects);
                let Some(current) = self.selected.as_mut().filter(|s| s.key == key) else {
                    // A probe may finish opening a directory after its owner left.
                    effects.push(Effect::Release(key));
                    return;
                };
                if current.pending != Some(ask) {
                    return;
                }
                current.pending = None;
                if let Ok(Observed::Selected(scope)) = &result {
                    current.extent = Some(scope.extent);
                }
                if result.is_err() {
                    self.clear(effects);
                }
                effects.push(Effect::Answer(ask, result));
            }
        }
    }
}

pub(crate) fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    next.step(event, &mut effects);
    let transition = if *state == next { stay() } else { to(next) };
    effects.into_iter().fold(transition, Next::run)
}

// A new caller asks for a fresh read. None is owed after a restart.
pub(crate) fn work(_: &State) -> Owed<Effect, Event> {
    Owed::nothing()
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_lifecycle_api::{LiveWorkspace, WorkspaceId};
    use std::collections::BTreeMap;

    fn target() -> GitTarget {
        GitTarget {
            workspace: WorkspaceId("ws-1".into()),
            instance: "first".into(),
            assigned_at: 4,
            team: None,
        }
    }

    fn roots(version: u64) -> Roots {
        let ws = LiveWorkspace {
            instance: target().instance,
            teams: BTreeMap::new(),
            directory: LiveDirectory {
                cwd: "/selected".into(),
                assigned_at: 4,
                generation: version,
            },
        };
        Roots {
            version,
            live: LiveRoots(BTreeMap::from([(target().workspace, ws)])),
        }
    }

    fn discover(n: u64) -> Event {
        Event::Discover {
            ask: n,
            owner: "owner".into(),
            selection: n,
            key: n.to_string(),
            target: target(),
            roots: roots(1),
        }
    }

    fn finish(n: u64, version: u64) -> Event {
        Event::Observed {
            ask: n,
            key: n.to_string(),
            roots: roots(version),
            result: Ok(Observed::Selected(GitScope {
                scope: n.to_string(),
                extent: GitExtent::Checkout,
                linked: false,
                head: wire::GitHead::Unborn {
                    branch: wire::GitName::Text("main".into()),
                },
            })),
        }
    }

    fn reading(n: u64) -> State {
        let bound = update(&State::new(roots(1)), Event::Bound("owner".into()))
            .state
            .unwrap();
        update(&bound, discover(n)).state.unwrap()
    }

    #[test]
    fn a_reordered_request_or_completion_cannot_replace_the_latest_selection() {
        let first = reading(1);
        let moved = update(&first, discover(3));
        assert!(moved
            .effects
            .contains(&Effect::Answer(1, Err(GitFailure::Revoked))));
        let state = moved.state.unwrap();
        let late = update(&state, discover(2));
        assert!(late.state.is_none());
        assert_eq!(late.effects, [Effect::Answer(2, Err(GitFailure::Revoked))]);
        let old = update(&state, finish(1, 1));
        assert!(old.state.is_none());
        assert_eq!(old.effects, [Effect::Release("1".into())]);
        assert!(matches!(
            update(&state, finish(3, 1)).effects.as_slice(),
            [Effect::Answer(3, Ok(_))]
        ));
    }

    #[test]
    fn a_request_cannot_pick_up_a_directory_granted_while_it_waited() {
        let current = update(&State::new(roots(2)), Event::Bound("owner".into()))
            .state
            .unwrap();
        for earlier in [roots(1), Roots::default()] {
            let mut request = discover(1);
            if let Event::Discover { roots, .. } = &mut request {
                *roots = earlier;
            }
            assert_eq!(
                update(&current, request).effects,
                [Effect::Answer(1, Err(GitFailure::Revoked))]
            );
        }
    }

    #[test]
    fn a_new_generation_at_completion_revokes_even_the_same_path_and_assignment() {
        let changed = update(&reading(1), finish(1, 2));
        assert!(changed.state.unwrap().selected.is_none());
        let replies: Vec<_> = changed
            .effects
            .iter()
            .filter(|e| matches!(e, Effect::Answer(..)))
            .collect();
        assert_eq!(replies, [&Effect::Answer(1, Err(GitFailure::Revoked))]);
    }
}
