//! The teams' shapes on disk, behind [`ShapeStore`]: `arrangements.json` in
//! KeepDeck's home, written atomically, one write at a time, never an older
//! revision over a newer; moved aside into the quarantine lane the deck's
//! document keeps too.
//!
//! Its form, version 1:
//!
//! ```text
//! {"version": 1,
//!  "teams": {"team-k3x": {"v": 1, "shape": {"kind": "split", "axis": "across", "parts": [
//!              {"weight": 3.0, "tree": {"kind": "leaf", "pane": "pane-1", "focused": true}},
//!              {"weight": 2.0, "tree": {"kind": "leaf", "pane": "pane-2"}}]}},
//!            "team-old": <whatever another build wrote>},
//!  "arrivals": {"team-k3x": {"pane-7": "pane-2"}}}
//! ```
//!
//! How it reads:
//!
//! - A file that is not a JSON object, holds no `teams` object or no whole
//!   number for its `version` is unreadable; a `version` above 1 is a newer
//!   build's.
//! - A team's row of another `v` than 1 — a newer build's — or of no `v`
//!   is kept as its text and written back byte for byte.
//! - A team's row of `v` 1 is its shape when it is `{v: 1, shape}` and its
//!   tree is a shape (`Tree::valid`). One that is not is dropped, and why
//!   said in the log: the team stands in the even grid, and the next write
//!   leaves the row out.
//! - A leaf says `focused` only when it is Focus's place; one with none — of
//!   a file written before it — is not.
//! - A file written before `arrivals` reads with none; an arrival that does
//!   not decode is dropped, and the rest read.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use keepdeck_lifecycle_api::{PaneId, TeamId};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::Value;

use super::LOG;
use crate::domain::machine::store::{Doc, NotWritten, Read, ShapeStore};
use crate::domain::shape::{Axis, Kept, Part, Shape, Tree};

/// The shapes' file in KeepDeck's home.
const FILE: &str = "arrangements.json";

/// The file's version this build writes, and the newest it reads.
const FORMAT: u64 = 1;

/// A row's version this build writes, and the one it reads.
const ROW: u64 = 1;

/// The shapes kept in KeepDeck's home.
pub struct FileShapeStore {
    path: PathBuf,
    /// The revision last written, held while the file is written or moved
    /// aside: one write at a time, and none of a revision no newer.
    written: Mutex<u64>,
}

impl FileShapeStore {
    /// The store of the shapes in `home`, nothing written by it yet.
    pub fn at_home(home: &Path) -> FileShapeStore {
        FileShapeStore {
            path: home.join(FILE),
            written: Mutex::new(0),
        }
    }
}

impl ShapeStore for FileShapeStore {
    fn load(&self) -> Read {
        match fs::read(&self.path) {
            Ok(bytes) => decode(&bytes),
            Err(e) if e.kind() == ErrorKind::NotFound => Read::Missing,
            Err(_) => Read::Failed,
        }
    }

    fn quarantine(&self) -> bool {
        let _one = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        keepdeck_fs::quarantine(&self.path).is_ok()
    }

    fn save(&self, rev: u64, doc: &Doc) -> Result<(), NotWritten> {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if rev <= *written {
            return Ok(());
        }
        let bytes = encode(doc).ok_or(NotWritten)?;
        keepdeck_fs::write_atomic(&self.path, &bytes).map_err(|_| NotWritten)?;
        *written = rev;
        Ok(())
    }
}

/// What the file's `bytes` keep.
fn decode(bytes: &[u8]) -> Read {
    let Ok(file) = serde_json::from_slice::<BTreeMap<String, Box<RawValue>>>(bytes) else {
        return Read::Unreadable;
    };
    match file
        .get("version")
        .map(|raw| serde_json::from_str::<u64>(raw.get()))
    {
        Some(Ok(version)) if version > FORMAT => return Read::Newer,
        Some(Ok(_)) => {}
        None | Some(Err(_)) => return Read::Unreadable,
    }
    let teams = file
        .get("teams")
        .map(|raw| serde_json::from_str::<BTreeMap<TeamId, Box<RawValue>>>(raw.get()));
    let Some(Ok(teams)) = teams else {
        return Read::Unreadable;
    };
    Read::Stored(Doc {
        teams: teams
            .into_iter()
            .filter_map(|(team, row)| {
                let shape = shape_of(&team, &row)?;
                Some((team, shape))
            })
            .collect(),
        arrivals: file
            .get("arrivals")
            .map(|raw| arrivals_of(raw))
            .unwrap_or_default(),
    })
}

/// The shape `team`'s `row` keeps: the row as its text, when it is not of
/// this build's `v`; its tree, when it is and reads as a shape; none — the
/// row dropped, and why said in the log — when it is and does not.
fn shape_of(team: &TeamId, row: &RawValue) -> Option<Shape> {
    if !matches!(serde_json::from_str(row.get()), Ok(RowVersion { v: ROW })) {
        return Some(Shape::Unreadable(Kept(row.get().to_owned())));
    }
    match serde_json::from_str::<RowOnDisk>(row.get()) {
        Ok(RowOnDisk { shape, .. }) => {
            let tree = Tree::from(shape);
            if tree.valid() {
                return Some(Shape::Custom(tree));
            }
            log::warn!(target: LOG, "{}'s row is dropped: its tree is no shape", team.0);
        }
        Err(error) => log::warn!(target: LOG, "{}'s row is dropped: {error}", team.0),
    }
    None
}

/// The arrivals `raw` keeps, by team: each newcomer and its source that
/// decode, none of what does not.
fn arrivals_of(raw: &RawValue) -> BTreeMap<TeamId, BTreeMap<PaneId, PaneId>> {
    let Ok(Value::Object(teams)) = serde_json::from_str(raw.get()) else {
        return BTreeMap::new();
    };
    teams
        .into_iter()
        .filter_map(|(team, arrivals)| {
            let Value::Object(arrivals) = arrivals else {
                return None;
            };
            let arrivals: BTreeMap<PaneId, PaneId> = arrivals
                .into_iter()
                .filter_map(|(pane, after)| {
                    Some((PaneId::parse(&pane)?, PaneId::parse(after.as_str()?)?))
                })
                .collect();
            (!arrivals.is_empty()).then_some((TeamId(team), arrivals))
        })
        .collect()
}

/// The file's text for `doc`: none when a row kept as text is no JSON.
fn encode(doc: &Doc) -> Option<Vec<u8>> {
    let mut teams = BTreeMap::new();
    for (team, shape) in &doc.teams {
        let row = match shape {
            Shape::Even => continue,
            Shape::Custom(tree) => Row::Shape(RowOnDisk {
                v: ROW,
                shape: TreeOnDisk::from(tree),
            }),
            Shape::Unreadable(Kept(text)) => Row::Kept(RawValue::from_string(text.clone()).ok()?),
        };
        teams.insert(team, row);
    }
    let file = FileOnDisk {
        version: FORMAT,
        teams,
        arrivals: &doc.arrivals,
    };
    serde_json::to_vec_pretty(&file).ok()
}

#[derive(Serialize)]
struct FileOnDisk<'a> {
    version: u64,
    teams: BTreeMap<&'a TeamId, Row>,
    arrivals: &'a BTreeMap<TeamId, BTreeMap<PaneId, PaneId>>,
}

/// A team's row as it is written: a shape of this build's, or the text of
/// one it could not read.
#[derive(Serialize)]
#[serde(untagged)]
enum Row {
    Shape(RowOnDisk),
    Kept(Box<RawValue>),
}

/// The `v` of a team's row, whatever else it holds.
#[derive(Deserialize)]
struct RowVersion {
    v: u64,
}

#[derive(Serialize, Deserialize)]
struct RowOnDisk {
    v: u64,
    shape: TreeOnDisk,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum TreeOnDisk {
    Leaf {
        pane: PaneId,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        focused: bool,
    },
    Split {
        axis: AxisOnDisk,
        parts: Vec<PartOnDisk>,
    },
}

#[derive(Serialize, Deserialize)]
struct PartOnDisk {
    weight: f64,
    tree: TreeOnDisk,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum AxisOnDisk {
    Across,
    Down,
}

impl From<TreeOnDisk> for Tree {
    fn from(tree: TreeOnDisk) -> Tree {
        match tree {
            TreeOnDisk::Leaf { pane, focused } => Tree::Leaf { pane, focused },
            TreeOnDisk::Split { axis, parts } => Tree::Split {
                axis: match axis {
                    AxisOnDisk::Across => Axis::Across,
                    AxisOnDisk::Down => Axis::Down,
                },
                parts: parts
                    .into_iter()
                    .map(|part| Part {
                        weight: part.weight,
                        tree: Tree::from(part.tree),
                    })
                    .collect(),
            },
        }
    }
}

impl From<&Tree> for TreeOnDisk {
    fn from(tree: &Tree) -> TreeOnDisk {
        match tree {
            Tree::Leaf { pane, focused } => TreeOnDisk::Leaf {
                pane: *pane,
                focused: *focused,
            },
            Tree::Split { axis, parts } => TreeOnDisk::Split {
                axis: match axis {
                    Axis::Across => AxisOnDisk::Across,
                    Axis::Down => AxisOnDisk::Down,
                },
                parts: parts
                    .iter()
                    .map(|part| PartOnDisk {
                        weight: part.weight,
                        tree: TreeOnDisk::from(&part.tree),
                    })
                    .collect(),
            },
        }
    }
}
