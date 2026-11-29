//! The catalog as a door reads it: from the states the machine publishes,
//! never from a copy the page holds.

use keepdeck_fsm_runtime::At;
use serde::Serialize;
use tokio::sync::watch;
use ts_rs::TS;

use crate::domain::catalog::Fingerprint;
use crate::domain::machine::State;
use crate::domain::role::Role;

/// A door's question, judged against the catalog as it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Judged<T> {
    /// The verdict, and the catalog it was reached against, by its
    /// fingerprint — the name a caller compares with the one it was told.
    Judged { catalog: Fingerprint, verdict: T },
    /// The catalog was gone before it read the folder: there is nothing to
    /// judge against.
    Gone,
}

/// `judgement` of the catalog's roles in `states` — waiting while the
/// folder is still being read, which its read bounds in time; on the
/// built-ins when it could not be read. A catalog whose machine went after
/// it was read is judged as it was last: what every reader of roles holds
/// then, and what the page is told it is.
pub async fn judge<T>(mut states: watch::Receiver<At<State>>, judgement: impl FnOnce(&[Role]) -> T) -> Judged<T> {
    loop {
        // Taken out of the borrow before any await.
        let catalog = states.borrow_and_update().value.catalog();
        if let Some(catalog) = catalog {
            return Judged::Judged { catalog: Fingerprint::of(&catalog.roles), verdict: judgement(&catalog.roles) };
        }
        if states.changed().await.is_err() {
            return Judged::Gone;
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

    #[tokio::test]
    async fn a_folder_read_is_judged_as_it_stands_and_named_by_its_fingerprint() {
        let (_machine, states) = watch::channel(at(known(&[("docs", DOCS)])));
        let Judged::Judged { catalog, verdict } = judge(states, ids).await else { panic!("gone") };
        let roles = merge(&BTreeMap::from([("docs".to_string(), read_entry(DOCS.as_bytes()))])).roles;
        assert_eq!((catalog, verdict), (Fingerprint::of(&roles), ids(&roles)));
    }

    #[tokio::test]
    async fn a_folder_that_could_not_be_read_is_judged_on_the_built_ins() {
        let (_machine, states) = watch::channel(at(Folder::Unreadable { fault: FolderFault::NoAnswer }));
        let built_ins = merge(&BTreeMap::new()).roles;
        assert_eq!(judge(states, ids).await, Judged::Judged { catalog: Fingerprint::of(&built_ins), verdict: ids(&built_ins) });
    }

    #[tokio::test]
    async fn a_door_waits_for_the_folder_s_read() {
        let (machine, states) = watch::channel(at(Folder::Unread));
        let asked = tokio::spawn(judge(states, ids));
        tokio::task::yield_now().await;
        assert!(!asked.is_finished(), "nothing to judge against yet");
        machine.send(at(known(&[("docs", DOCS)]))).unwrap();
        let Judged::Judged { verdict, .. } = asked.await.unwrap() else { panic!("gone") };
        assert!(verdict.contains(&"docs".to_string()));
    }

    #[tokio::test]
    async fn a_catalog_gone_before_its_read_judges_nothing() {
        let (machine, states) = watch::channel(at(Folder::Unread));
        drop(machine);
        assert_eq!(judge(states, ids).await, Judged::Gone);
    }

    #[tokio::test]
    async fn a_catalog_gone_after_its_read_is_judged_as_it_was_last() {
        let (machine, states) = watch::channel(at(known(&[("docs", DOCS)])));
        drop(machine);
        let Judged::Judged { verdict, .. } = judge(states, ids).await else { panic!("gone") };
        assert!(verdict.contains(&"docs".to_string()));
    }
}
