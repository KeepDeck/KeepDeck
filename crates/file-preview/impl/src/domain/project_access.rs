//! A legacy project call may have several independent owners. Only an
//! owner present at admission can finish a read or keep a subscription.
use super::{Binding, PreviewFailure};
use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::{PluginRoots, WorkspaceId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Deserialize, TS)]
#[ts(export, export_to = "filePreview/")]
pub struct ProjectWorkspace {
    pub id: WorkspaceId,
    pub instance: String,
    pub cwd: String,
    pub panes: BTreeMap<String, Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
enum Owner {
    First(Binding),
    Pane {
        workspace: WorkspaceId,
        instance: String,
        pane: String,
    },
}

type Grants = BTreeMap<String, Vec<Owner>>;

#[derive(Debug, Deserialize, Serialize, TS)]
#[ts(export, export_to = "filePreview/")]
pub struct ProjectAccess {
    path: String,
    // The page passes the owners back unchanged. Only the keys go to
    // the existing project file and Git commands for containment.
    #[ts(type = "Record<string, unknown>")]
    grants: Grants,
}

fn confirmed(page: &[ProjectWorkspace], live: &PluginRoots) -> Grants {
    let mut grants = Grants::new();
    for ws in page {
        if ws.cwd.is_empty() || ws.instance.is_empty() {
            continue;
        }
        if let Some(first) = live
            .0
            .get(&ws.id)
            .filter(|first| first.instance == ws.instance && first.directory.cwd == ws.cwd)
        {
            grants
                .entry(ws.cwd.clone())
                .or_default()
                .push(Owner::First(Binding::new(
                    &ws.id,
                    &ws.instance,
                    None,
                    &first.directory,
                )));
        }
        // A fixed pane start can outlive a change of team or first folder.
        // Neither the team's current target nor other visible folders grant it.
        for (pane, cwd) in &ws.panes {
            if let Some(cwd) = cwd.as_ref().filter(|cwd| !cwd.is_empty()) {
                grants.entry(cwd.clone()).or_default().push(Owner::Pane {
                    workspace: ws.id.clone(),
                    instance: ws.instance.clone(),
                    pane: pane.clone(),
                });
            }
        }
    }
    grants
}

pub(crate) struct Check {
    grants: Grants,
}

impl Check {
    pub(crate) fn begin(page: &[ProjectWorkspace], live: &PluginRoots) -> Self {
        Self {
            grants: confirmed(page, live),
        }
    }

    pub(crate) fn roots(&self) -> Vec<String> {
        self.grants.keys().cloned().collect()
    }
}

pub(crate) struct Resolved<'a> {
    pub path: String,
    pub roots: Vec<String>,
    pub page: &'a [ProjectWorkspace],
    pub live: &'a PluginRoots,
}

pub(crate) fn update(
    original: Option<&ProjectAccess>,
    mut check: Check,
    event: Resolved<'_>,
) -> Next<ProjectAccess, PreviewFailure> {
    let denied = || stay().run(PreviewFailure::Denied);
    if original.is_some_and(|grant| grant.path != event.path) {
        return denied();
    }
    let current = confirmed(event.page, event.live);
    check.grants.retain(|cwd, owners| {
        if !event.roots.contains(cwd) {
            return false;
        }
        owners.retain(|owner| {
            current.get(cwd).is_some_and(|now| now.contains(owner))
                && original.is_none_or(|grant| {
                    grant.grants.get(cwd).is_some_and(|old| old.contains(owner))
                })
        });
        !owners.is_empty()
    });
    if check.grants.is_empty() {
        return denied();
    }
    to(ProjectAccess {
        path: event.path,
        grants: check.grants,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepdeck_lifecycle_api::{LiveDirectory, PluginWorkspace};
    use std::sync::Arc;

    fn workspace(path: &str) -> ProjectWorkspace {
        ProjectWorkspace {
            id: WorkspaceId(path.into()),
            instance: format!("instance-{path}"),
            cwd: path.into(),
            panes: BTreeMap::new(),
        }
    }

    fn live(page: &[ProjectWorkspace]) -> PluginRoots {
        let mut live = PluginRoots::default();
        for ws in page {
            let first = PluginWorkspace {
                instance: ws.instance.clone(),
                directory: LiveDirectory {
                    cwd: ws.cwd.clone(),
                    assigned_at: 1,
                    generation: 1,
                },
            };
            Arc::make_mut(&mut live.0).insert(ws.id.clone(), first);
        }
        live
    }

    // One resolved directory shared by a watch and its delayed replies.
    fn check(
        path: &str,
        page: &[ProjectWorkspace],
        live: &PluginRoots,
        original: Option<&ProjectAccess>,
    ) -> Option<ProjectAccess> {
        let event = Resolved {
            path: path.into(),
            roots: vec![path.into()],
            page,
            live,
        };
        update(original, Check::begin(page, live), event).state
    }

    #[test]
    fn only_a_continuous_grant_can_finish_a_request() {
        let mut page = [workspace("/a"), workspace("/neighbor")];
        let mut roots = live(&page);
        let a = check("/a", &page, &roots, None).unwrap();
        let other = check("/neighbor", &page, &roots, None).unwrap();
        assert!(check("/a", &page, &roots, Some(&a)).is_some());
        // The deck can show a replacement before it has been saved.
        page[0].cwd = "/b".into();
        assert!(check("/b", &page, &roots, None).is_none());
        page[0].cwd = "/a".into();
        // The consumer missed the intervening withdrawal and sees the
        // same path, instance and assigned_at after a failed edit.
        let first = Arc::make_mut(&mut roots.0).get_mut(&page[0].id).unwrap();
        first.directory.generation += 1;
        assert!(check("/a", &page, &roots, Some(&a)).is_none());
        assert!(check("/neighbor", &page, &roots, Some(&other)).is_some());
        assert!(check("/a", &page, &roots, None).is_some());
    }

    #[test]
    fn a_pane_must_already_have_granted_the_path_to_keep_a_read_alive() {
        let mut page = [workspace("/a")];
        let roots = live(&page);
        let before = check("/a", &page, &roots, None).unwrap();
        page[0].panes.insert("old".into(), Some("/a".into()));
        let shared = check("/a", &page, &roots, None).unwrap();
        let revoked = PluginRoots::default();
        assert!(check("/a", &page, &revoked, Some(&before)).is_none());
        assert!(check("/a", &page, &revoked, Some(&shared)).is_some());
        page[0].panes.remove("old");
        page[0].panes.insert("new".into(), Some("/a".into()));
        assert!(check("/a", &page, &revoked, Some(&shared)).is_none());
    }
}
