//! A legacy project call may have several independent owners. Only an
//! owner present at admission can finish a read or keep a subscription.
use super::{Binding, PreviewFailure};
use keepdeck_fsm::{stay, to, Next};
use keepdeck_lifecycle_api::{PluginRoots, ProjectId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Deserialize, TS)]
#[ts(export, export_to = "filePreview/")]
pub struct ProjectAccessEntry {
    pub id: ProjectId,
    pub instance: String,
    /// The folders attached to it on the page, in no order of meaning.
    pub folders: Vec<String>,
    pub panes: BTreeMap<String, Option<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
enum Owner {
    Folder(Binding),
    Pane {
        project: ProjectId,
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

fn confirmed(page: &[ProjectAccessEntry], live: &PluginRoots) -> Grants {
    let mut grants = Grants::new();
    for project in page {
        if project.instance.is_empty() {
            continue;
        }
        let attached = live.0.get(&project.id).filter(|live| live.instance == project.instance);
        for directory in attached.iter().flat_map(|live| live.folders.values()) {
            if project.folders.contains(&directory.cwd) {
                let owner = Owner::Folder(Binding::new(&project.id, &project.instance, None, directory));
                grants.entry(directory.cwd.clone()).or_default().push(owner);
            }
        }
        // A fixed pane start can outlive a change of team or of the folders.
        // Neither the team's current target nor another folder grants it.
        for (pane, cwd) in &project.panes {
            if let Some(cwd) = cwd.as_ref().filter(|cwd| !cwd.is_empty()) {
                grants.entry(cwd.clone()).or_default().push(Owner::Pane {
                    project: project.id.clone(),
                    instance: project.instance.clone(),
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
    pub(crate) fn begin(page: &[ProjectAccessEntry], live: &PluginRoots) -> Self {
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
    pub page: &'a [ProjectAccessEntry],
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
    use keepdeck_lifecycle_api::{LiveDirectory, PluginProject};
    use std::sync::Arc;

    fn project(path: &str) -> ProjectAccessEntry {
        ProjectAccessEntry {
            id: ProjectId(path.into()),
            instance: format!("instance-{path}"),
            folders: vec![path.into()],
            panes: BTreeMap::new(),
        }
    }

    fn live(page: &[ProjectAccessEntry]) -> PluginRoots {
        let mut live = PluginRoots::default();
        for project in page {
            let attached = |cwd: &String| (cwd.clone(), LiveDirectory { cwd: cwd.clone(), assigned_at: 1, generation: 1 });
            let row = PluginProject {
                instance: project.instance.clone(),
                folders: project.folders.iter().map(attached).collect(),
            };
            Arc::make_mut(&mut live.0).insert(project.id.clone(), row);
        }
        live
    }

    // One resolved directory shared by a watch and its delayed replies.
    fn check(
        path: &str,
        page: &[ProjectAccessEntry],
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
        let mut page = [project("/a"), project("/neighbor")];
        let mut roots = live(&page);
        let a = check("/a", &page, &roots, None).unwrap();
        let other = check("/neighbor", &page, &roots, None).unwrap();
        assert!(check("/a", &page, &roots, Some(&a)).is_some());
        // The deck can show a replacement before it has been saved.
        page[0].folders = vec!["/b".into()];
        assert!(check("/b", &page, &roots, None).is_none());
        page[0].folders = vec!["/a".into()];
        // The consumer missed the intervening withdrawal and sees the
        // same path, instance and assigned_at after a failed edit.
        let row = Arc::make_mut(&mut roots.0).get_mut(&page[0].id).unwrap();
        row.folders.get_mut("/a").unwrap().generation += 1;
        assert!(check("/a", &page, &roots, Some(&a)).is_none());
        assert!(check("/neighbor", &page, &roots, Some(&other)).is_some());
        assert!(check("/a", &page, &roots, None).is_some());
    }

    #[test]
    fn only_folders_both_sides_hold_grant_access_whatever_their_order() {
        let mut page = [project("/a")];
        page[0].folders.push("/b".into());
        let roots = live(&page);
        let granted = |page: &[ProjectAccessEntry]| ["/a", "/b"].map(|path| check(path, page, &roots, None));
        let [a, b] = granted(&page).map(Option::unwrap);
        page[0].folders.reverse();
        for (path, grant) in [("/a", &a), ("/b", &b)] {
            assert!(check(path, &page, &roots, Some(grant)).is_some());
        }
        // A path only the page names is not the project's.
        page[0].folders = vec!["/elsewhere".into()];
        assert!(check("/elsewhere", &page, &roots, None).is_none());
        assert!(granted(&page).iter().all(Option::is_none));
        page[0].folders.clear();
        assert!(granted(&page).iter().all(Option::is_none));
    }

    #[test]
    fn a_pane_must_already_have_granted_the_path_to_keep_a_read_alive() {
        let mut page = [project("/a")];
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
