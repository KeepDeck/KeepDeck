//! The catalog as a door reads it: from the states the machine publishes,
//! never from a copy the page holds.
//!
//! A door always judges against the catalog the page holds, so what a
//! picker offers is what a door admits. The page is always told one: the
//! folder as read, the built-ins when it could not be read, and the last
//! catalog told — the built-ins when none was — once the machine is gone.
//! So is a door, and it never answers "no catalog".

use keepdeck_fsm_runtime::At;
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use crate::domain::catalog::Fingerprint;
use crate::domain::machine::{Preview, RoleCatalog, State};
use crate::domain::role::{Place, Role};

/// A door's verdict, and the catalog it was reached against, by its
/// fingerprint — the name a caller compares with the one it was told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "roles/")]
pub struct Judged<T> {
    pub catalog: Fingerprint,
    pub verdict: T,
}

fn judged<T>(roles: &[Role], judgement: impl FnOnce(&[Role]) -> T) -> Judged<T> {
    Judged { catalog: Fingerprint::of(roles), verdict: judgement(roles) }
}

/// `judgement` of the catalog's roles in `states`, waiting while the folder
/// is still being read — which its read bounds in time.
pub async fn judge<T>(mut states: watch::Receiver<At<State>>, judgement: impl FnOnce(&[Role]) -> T) -> Judged<T> {
    loop {
        // Taken out of the borrow before any await.
        let catalog = states.borrow_and_update().value.catalog();
        if let Some(catalog) = catalog {
            return judged(&catalog.roles, judgement);
        }
        if states.changed().await.is_err() {
            return without_catalog(judgement);
        }
    }
}

/// `judgement` where no catalog read the folder: on the roles the page is
/// told then — the built-ins.
pub fn without_catalog<T>(judgement: impl FnOnce(&[Role]) -> T) -> Judged<T> {
    judged(&RoleCatalog::stopped(None).roles, judgement)
}

/// What a create of a role under `label` at `place` would come to, against
/// the folder in `states` — its files that brief nobody included — waiting
/// while it is still being read, as a create waits; and nothing can be
/// made once the machine is gone.
pub async fn preview(mut states: watch::Receiver<At<State>>, label: &str, place: &Place) -> Judged<Preview> {
    loop {
        // Taken out of the borrow before any await.
        let answer = {
            let state = &states.borrow_and_update().value;
            state.preview(label, place).zip(state.catalog())
        };
        if let Some((preview, catalog)) = answer {
            return judged(&catalog.roles, |_| preview);
        }
        if states.changed().await.is_err() {
            return without_catalog(|_| Preview::NotRunning);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::domain::catalog::merge;
    use crate::domain::file::{read_entry, FolderFault};
    use crate::domain::machine::Folder;

    fn at(folder: Folder) -> At<State> {
        At { version: 0, value: State { folder, ..State::default() } }
    }

    fn known(files: &[(&str, &str)]) -> Folder {
        let entries: BTreeMap<String, _> = files.iter().map(|(id, json)| (id.to_string(), read_entry(json.as_bytes()))).collect();
        let briefed = Fingerprint::of(&merge(&entries).roles);
        Folder::Known { entries, briefed, reread_failed: false }
    }

    const DOCS: &str = r#"{"label":"Docs","summary":"writes","charter":["You WRITE."]}"#;

    fn ids(roles: &[Role]) -> Vec<String> {
        roles.iter().map(|role| role.id.clone()).collect()
    }

    fn built_ins() -> Judged<Vec<String>> {
        let roles = merge(&BTreeMap::new()).roles;
        Judged { catalog: Fingerprint::of(&roles), verdict: ids(&roles) }
    }

    #[tokio::test]
    async fn a_folder_read_is_judged_as_it_stands_and_named_by_its_fingerprint() {
        let (_machine, states) = watch::channel(at(known(&[("docs", DOCS)])));
        let roles = merge(&BTreeMap::from([("docs".to_string(), read_entry(DOCS.as_bytes()))])).roles;
        assert_eq!(judge(states, ids).await, Judged { catalog: Fingerprint::of(&roles), verdict: ids(&roles) });
    }

    #[tokio::test]
    async fn a_folder_that_could_not_be_read_is_judged_on_the_built_ins() {
        let (_machine, states) = watch::channel(at(Folder::Unreadable { fault: FolderFault::NoAnswer }));
        assert_eq!(judge(states, ids).await, built_ins());
    }

    #[tokio::test]
    async fn a_door_waits_for_the_folder_s_read() {
        let (machine, states) = watch::channel(at(Folder::Unread));
        let asked = tokio::spawn(judge(states, ids));
        tokio::task::yield_now().await;
        assert!(!asked.is_finished(), "nothing to judge against yet");
        machine.send(at(known(&[("docs", DOCS)]))).unwrap();
        assert!(asked.await.unwrap().verdict.contains(&"docs".to_string()));
    }

    #[tokio::test]
    async fn a_catalog_gone_before_its_read_is_judged_on_the_built_ins_the_page_is_told() {
        let (machine, states) = watch::channel(at(Folder::Unread));
        drop(machine);
        assert_eq!(judge(states, ids).await, built_ins());
        assert_eq!(built_ins().verdict, ids(&RoleCatalog::stopped(None).roles));
        assert_eq!(without_catalog(ids), built_ins());
    }

    #[tokio::test]
    async fn a_catalog_gone_after_its_read_is_judged_as_it_was_last() {
        let (machine, states) = watch::channel(at(known(&[("docs", DOCS)])));
        drop(machine);
        assert!(judge(states, ids).await.verdict.contains(&"docs".to_string()));
    }

    fn declared() -> Place {
        Place::Declares { standing: crate::domain::role::DeclaredStanding::Reports, repeatable: true }
    }

    #[tokio::test]
    async fn a_preview_waits_for_the_folder_s_read_and_judges_its_files_as_they_stand() {
        let (machine, states) = watch::channel(at(Folder::Unread));
        let asked = tokio::spawn(async move { preview(states, "Blob", &declared()).await });
        tokio::task::yield_now().await;
        assert!(!asked.is_finished(), "as a create waits for the read");
        // A file that briefs nobody holds its id all the same; the answer
        // names the catalog it was judged against, a role of one's own in it.
        machine.send(at(known(&[("docs", DOCS), ("blob", "not json")]))).unwrap();
        let answer = asked.await.unwrap();
        assert_eq!(answer.verdict, Preview::Refused { refusal: crate::domain::machine::Refusal::Taken });
        let files = BTreeMap::from([("docs".to_string(), read_entry(DOCS.as_bytes())), ("blob".to_string(), read_entry(b"not json"))]);
        assert_eq!(answer.catalog, Fingerprint::of(&merge(&files).roles));
    }

    #[tokio::test]
    async fn nothing_can_be_previewed_once_the_machine_is_gone_before_its_read() {
        let (machine, states) = watch::channel(at(Folder::Unread));
        drop(machine);
        assert_eq!(preview(states, "Docs", &declared()).await.verdict, Preview::NotRunning);
    }
}
