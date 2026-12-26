use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use keepdeck_lifecycle_api::{PaneId, TeamId};
use serde_json::{json, Value};

use super::{FileShapeStore, FILE};
use crate::domain::machine::store::{Doc, NotWritten, Read, ShapeStore};
use crate::domain::shape::{Axis, Kept, Part, Shape, Tree};

fn team(id: &str) -> TeamId {
    TeamId(id.into())
}

fn leaf(n: u64) -> Tree {
    Tree::leaf(PaneId(n))
}

fn split(axis: Axis, parts: Vec<(f64, Tree)>) -> Tree {
    let parts = parts
        .into_iter()
        .map(|(weight, tree)| Part { weight, tree })
        .collect();
    Tree::Split { axis, parts }
}

/// pane-1 at 3 beside a column of pane-2 over pane-3 at 2.
fn person_s() -> Tree {
    split(
        Axis::Across,
        vec![
            (3.0, leaf(1)),
            (2.0, split(Axis::Down, vec![(1.0, leaf(2)), (1.0, leaf(3))])),
        ],
    )
}

fn arrivals(of: &[(&str, &[(u64, u64)])]) -> BTreeMap<TeamId, BTreeMap<PaneId, PaneId>> {
    of.iter()
        .map(|(id, pairs)| {
            let pairs = pairs
                .iter()
                .map(|&(pane, after)| (PaneId(pane), PaneId(after)));
            (team(id), pairs.collect())
        })
        .collect()
}

fn doc(teams: Vec<(&str, Shape)>, arrivals: BTreeMap<TeamId, BTreeMap<PaneId, PaneId>>) -> Doc {
    let teams = teams
        .into_iter()
        .map(|(id, shape)| (team(id), shape))
        .collect();
    Doc { teams, arrivals }
}

/// A home whose shapes' file holds `text`, and its store.
fn holding(text: &str) -> (tempfile::TempDir, FileShapeStore) {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join(FILE), text).unwrap();
    let store = FileShapeStore::at_home(home.path());
    (home, store)
}

fn stored(read: Read) -> Doc {
    match read {
        Read::Stored(doc) => doc,
        other => panic!("not stored: {other:?}"),
    }
}

/// The files of `home`, by name.
fn names(home: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(home)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn what_is_written_reads_back_as_it_was() {
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let kept = doc(
        vec![
            ("team-a", Shape::Custom(person_s())),
            ("team-b", Shape::Custom(leaf(4))),
        ],
        arrivals(&[("team-a", &[(7, 2)])]),
    );
    assert_eq!(store.save(1, &kept), Ok(()));
    assert_eq!(store.load(), Read::Stored(kept));
}

#[test]
fn the_file_is_written_in_its_form_version_1() {
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let kept = doc(
        vec![("team-k3x", Shape::Custom(person_s()))],
        arrivals(&[("team-k3x", &[(7, 2)])]),
    );
    store.save(1, &kept).unwrap();
    let text = fs::read_to_string(home.path().join(FILE)).unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    let form = json!({
        "version": 1,
        "teams": { "team-k3x": { "v": 1, "shape": {
            "kind": "split", "axis": "across", "parts": [
                { "weight": 3.0, "tree": { "kind": "leaf", "pane": "pane-1" } },
                { "weight": 2.0, "tree": { "kind": "split", "axis": "down", "parts": [
                    { "weight": 1.0, "tree": { "kind": "leaf", "pane": "pane-2" } },
                    { "weight": 1.0, "tree": { "kind": "leaf", "pane": "pane-3" } } ] } } ] } } },
        "arrivals": { "team-k3x": { "pane-7": "pane-2" } }
    });
    assert_eq!(written, form);
}

#[test]
fn focus_s_place_is_written_on_its_leaf_alone_and_reads_back() {
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let focused = Tree::Leaf {
        pane: PaneId(2),
        focused: true,
    };
    let tree = split(Axis::Across, vec![(0.6, focused), (0.4, leaf(1))]);
    let kept = doc(vec![("team-a", Shape::Custom(tree))], BTreeMap::new());
    store.save(1, &kept).unwrap();
    let text = fs::read_to_string(home.path().join(FILE)).unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        written["teams"]["team-a"],
        json!({ "v": 1, "shape": { "kind": "split", "axis": "across", "parts": [
            { "weight": 0.6, "tree": { "kind": "leaf", "pane": "pane-2", "focused": true } },
            { "weight": 0.4, "tree": { "kind": "leaf", "pane": "pane-1" } } ] } })
    );
    assert_eq!(store.load(), Read::Stored(kept));
}

#[test]
fn a_file_of_its_form_reads_whole_numbers_as_weights() {
    let text = r#"{"version": 1, "teams": {"team-k3x": {"v": 1, "shape": {
        "kind": "split", "axis": "across", "parts": [
            {"weight": 3, "tree": {"kind": "leaf", "pane": "pane-1"}},
            {"weight": 2, "tree": {"kind": "split", "axis": "down", "parts": [
                {"weight": 1, "tree": {"kind": "leaf", "pane": "pane-2"}},
                {"weight": 1, "tree": {"kind": "leaf", "pane": "pane-3"}}]}}]}}},
        "arrivals": {"team-k3x": {"pane-7": "pane-2"}}}"#;
    let (_home, store) = holding(text);
    assert_eq!(
        store.load(),
        Read::Stored(doc(
            vec![("team-k3x", Shape::Custom(person_s()))],
            arrivals(&[("team-k3x", &[(7, 2)])]),
        ))
    );
}

#[test]
fn the_even_grid_is_kept_as_nothing() {
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let given = doc(
        vec![
            ("team-a", Shape::Even),
            ("team-b", Shape::Custom(person_s())),
        ],
        BTreeMap::new(),
    );
    store.save(1, &given).unwrap();
    assert_eq!(
        stored(store.load()),
        doc(vec![("team-b", Shape::Custom(person_s()))], BTreeMap::new())
    );
}

#[test]
fn a_revision_no_newer_than_the_one_written_is_taken_as_written_and_not_written() {
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let fifth = doc(vec![("team-a", Shape::Custom(person_s()))], BTreeMap::new());
    let other = doc(vec![("team-a", Shape::Custom(leaf(9)))], BTreeMap::new());
    assert_eq!(store.save(5, &fifth), Ok(()));
    assert_eq!(
        store.save(4, &other),
        Ok(()),
        "an older revision is no failure"
    );
    assert_eq!(
        stored(store.load()),
        fifth,
        "the older revision was not written"
    );
    assert_eq!(store.save(5, &other), Ok(()));
    assert_eq!(stored(store.load()), fifth, "nor the same revision again");
    assert_eq!(store.save(6, &other), Ok(()));
    assert_eq!(stored(store.load()), other, "a newer one is");
}

#[cfg(unix)]
#[test]
fn a_revision_that_failed_to_be_written_is_written_when_asked_again() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let kept = doc(vec![("team-a", Shape::Custom(person_s()))], BTreeMap::new());
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let failed = store.save(5, &kept);
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        failed,
        Err(NotWritten),
        "a home that cannot be written to keeps nothing"
    );
    assert_eq!(store.load(), Read::Missing);
    assert_eq!(store.save(5, &kept), Ok(()));
    assert_eq!(
        stored(store.load()),
        kept,
        "the revision failed was not taken as written"
    );
}

#[test]
fn with_no_file_nothing_is_kept_yet() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(FileShapeStore::at_home(home.path()).load(), Read::Missing);
}

#[test]
fn a_file_the_disk_does_not_give_failed_to_be_read() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(FILE)).unwrap();
    assert_eq!(FileShapeStore::at_home(home.path()).load(), Read::Failed);
}

#[test]
fn a_file_not_of_the_form_is_unreadable() {
    for text in [
        "{not json",
        "",
        "null",
        "[1, 2]",
        r#"{"teams": {}}"#,
        r#"{"version": "1", "teams": {}}"#,
        r#"{"version": 1.5, "teams": {}}"#,
        r#"{"version": -1, "teams": {}}"#,
        r#"{"version": 1}"#,
        r#"{"version": 1, "teams": []}"#,
        r#"{"version": 1, "teams": {}} trailing"#,
    ] {
        assert_eq!(holding(text).1.load(), Read::Unreadable, "{text:?}");
    }
}

#[test]
fn a_file_of_a_newer_build_is_newer_whatever_it_holds() {
    for text in [
        r#"{"version": 2, "teams": {}}"#,
        r#"{"version": 2, "teams": "another form", "arrivals": 3}"#,
        r#"{"version": 2}"#,
    ] {
        assert_eq!(holding(text).1.load(), Read::Newer, "{text:?}");
    }
}

#[test]
fn an_unreadable_file_goes_aside_whole_into_the_quarantine_lane() {
    let (home, store) = holding("{not json");
    assert_eq!(store.load(), Read::Unreadable);
    assert!(store.quarantine());
    let names = names(home.path());
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(names[0].starts_with("arrangements.json.bak."), "{names:?}");
    assert_eq!(fs::read(home.path().join(&names[0])).unwrap(), b"{not json");
    assert_eq!(store.load(), Read::Missing, "the next read starts afresh");
}

#[test]
fn a_quarantine_with_no_file_is_done() {
    let home = tempfile::tempdir().unwrap();
    assert!(FileShapeStore::at_home(home.path()).quarantine());
    assert!(names(home.path()).is_empty());
}

#[cfg(unix)]
#[test]
fn a_quarantine_that_cannot_move_the_file_aside_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let (home, store) = holding("{not json");
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let aside = store.quarantine();
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!aside);
    assert_eq!(names(home.path()), [FILE], "the file stays where it was");
}

#[test]
fn arrivals_outlive_a_write_and_a_read() {
    let home = tempfile::tempdir().unwrap();
    let store = FileShapeStore::at_home(home.path());
    let kept = doc(
        vec![],
        arrivals(&[("team-a", &[(7, 2), (8, 2)]), ("team-b", &[(12, 4)])]),
    );
    store.save(1, &kept).unwrap();
    assert_eq!(stored(store.load()), kept);
}

#[test]
fn a_file_written_before_arrivals_reads_with_none() {
    let text = r#"{"version": 1, "teams": {"team-a": {"v": 1, "shape": {"kind": "leaf", "pane": "pane-4"}}}}"#;
    assert_eq!(
        stored(holding(text).1.load()),
        doc(vec![("team-a", Shape::Custom(leaf(4)))], BTreeMap::new())
    );
}

#[test]
fn an_arrival_that_does_not_decode_is_dropped_and_the_rest_read() {
    let text = r#"{"version": 1,
        "teams": {"team-a": {"v": 1, "shape": {"kind": "leaf", "pane": "pane-4"}}},
        "arrivals": {
            "team-a": {"pane-7": "pane-2", "pane-x": "pane-1", "pane-8": 3, "pane-9": "team-1"},
            "team-b": "not arrivals",
            "team-c": {"pane-4": "pane-3"},
            "team-d": {"pane-5": null}}}"#;
    assert_eq!(
        stored(holding(text).1.load()),
        doc(
            vec![("team-a", Shape::Custom(leaf(4)))],
            arrivals(&[("team-a", &[(7, 2)]), ("team-c", &[(4, 3)])]),
        )
    );
    let text = r#"{"version": 1,
        "teams": {"team-a": {"v": 1, "shape": {"kind": "leaf", "pane": "pane-4"}}},
        "arrivals": [1]}"#;
    assert_eq!(
        stored(holding(text).1.load()),
        doc(vec![("team-a", Shape::Custom(leaf(4)))], BTreeMap::new()),
        "arrivals of another form are none, and the shapes read"
    );
}

#[test]
fn a_row_of_another_build_is_kept_and_written_back_byte_for_byte() {
    let rows = [
        (
            "team-new",
            r#"{"v": 2,  "shape": {"kind":"spiral", "turns": [1, 2.50]}}"#,
        ),
        ("team-text", r#""любое значение""#),
        (
            "team-bare",
            r#"{"shape": {"kind": "leaf", "pane": "pane-1"}}"#,
        ),
    ];
    let teams: Vec<String> = rows
        .iter()
        .map(|(id, row)| format!("{id:?}: {row}"))
        .collect();
    let text = format!(
        r#"{{"version": 1, "teams": {{{}, "team-ok": {{"v": 1, "shape": {{"kind": "leaf", "pane": "pane-4"}}}}}}}}"#,
        teams.join(", ")
    );
    let (home, store) = holding(&text);
    let mut expected: Vec<(&str, Shape)> = rows
        .iter()
        .map(|(id, row)| (*id, Shape::Unreadable(Kept((*row).to_owned()))))
        .collect();
    expected.push(("team-ok", Shape::Custom(leaf(4))));
    let expected = doc(expected, BTreeMap::new());
    let read = stored(store.load());
    assert_eq!(read, expected);

    store.save(1, &read).unwrap();
    let written = fs::read_to_string(home.path().join(FILE)).unwrap();
    for (id, row) in rows {
        assert!(written.contains(row), "{id}'s row as it was in:\n{written}");
    }
    assert_eq!(
        stored(store.load()),
        expected,
        "and it reads again as it did"
    );
}

#[test]
fn a_row_of_this_build_that_is_no_shape_is_dropped_and_the_rest_read() {
    let rows = [
        ("team-form", r#"{"v": 1, "shape": {"kind": "leaf"}}"#),
        ("team-none", r#"{"v": 1}"#),
        (
            "team-one",
            r#"{"v":1,"shape":{"kind":"split","axis":"across","parts":[{"weight":1,"tree":{"kind":"leaf","pane":"pane-1"}}]}}"#,
        ),
        (
            "team-twice",
            r#"{"v":1,"shape":{"kind":"split","axis":"down","parts":[{"weight":1,"tree":{"kind":"leaf","pane":"pane-1"}},{"weight":1,"tree":{"kind":"leaf","pane":"pane-1"}}]}}"#,
        ),
        (
            "team-naught",
            r#"{"v":1,"shape":{"kind":"split","axis":"down","parts":[{"weight":0,"tree":{"kind":"leaf","pane":"pane-1"}},{"weight":1,"tree":{"kind":"leaf","pane":"pane-2"}}]}}"#,
        ),
    ];
    let teams: Vec<String> = rows
        .iter()
        .map(|(id, row)| format!("{id:?}: {row}"))
        .collect();
    let text = format!(
        r#"{{"version": 1, "teams": {{{}, "team-ok": {{"v": 1, "shape": {{"kind": "leaf", "pane": "pane-4"}}}}}},
            "arrivals": {{"team-ok": {{"pane-7": "pane-4"}}}}}}"#,
        teams.join(", ")
    );
    let (home, store) = holding(&text);
    let expected = doc(
        vec![("team-ok", Shape::Custom(leaf(4)))],
        arrivals(&[("team-ok", &[(7, 4)])]),
    );
    let read = stored(store.load());
    assert_eq!(read, expected, "each team but team-ok in the even grid");

    store.save(1, &read).unwrap();
    let written = fs::read_to_string(home.path().join(FILE)).unwrap();
    for (id, _) in rows {
        assert!(!written.contains(id), "{id}'s row left out of:\n{written}");
    }
}
