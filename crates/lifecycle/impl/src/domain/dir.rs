//! A directory as the lifecycle compares it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A directory's key: surrounding whitespace and trailing slashes do not make
/// another directory ("/repo/" and "/repo" are one folder). Not a
/// canonicalizer — no file system is read. The deck spells the same key in
/// TS (`normalizePath`) for the rules that stay there; here it is the key of
/// every claim, place and deletion target the arbiter holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, TS)]
#[ts(export, export_to = "lifecycle/", type = "string")]
pub struct Dir(String);

impl Serialize for Dir {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// A folder read from the wire is keyed like one built here.
impl<'de> Deserialize<'de> for Dir {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Dir::new(&String::deserialize(deserializer)?))
    }
}

impl Dir {
    pub fn new(path: &str) -> Dir {
        let trimmed = path.trim();
        let stripped = trimmed.trim_end_matches('/');
        Dir(if stripped.is_empty() { trimmed } else { stripped }.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Reserve a checkout and its contents conservatively on case-insensitive
    /// volumes. The native door also compares resolved filesystem aliases.
    pub fn overlaps(&self, other: &Dir) -> bool {
        self.contains(other) || other.contains(self)
    }

    pub fn contains(&self, other: &Dir) -> bool {
        let a = self.as_str().to_lowercase();
        let b = other.as_str().to_lowercase();
        a == "/" || b.strip_prefix(&a).is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_slashes_and_surrounding_space_are_the_same_directory() {
        assert_eq!(Dir::new(" /repo/wt// "), Dir::new("/repo/wt"));
        assert_eq!(Dir::new("/repo/wt").as_str(), "/repo/wt");
    }

    #[test]
    fn the_root_stays_the_root_and_other_paths_stay_apart() {
        assert_eq!(Dir::new("/").as_str(), "/");
        assert_eq!(Dir::new("///").as_str(), "///", "all slashes: kept as written, like the deck's rule");
        assert_ne!(Dir::new("/repo/a"), Dir::new("/repo/ab"));
        assert_ne!(Dir::new("/Repo"), Dir::new("/repo"), "no case folding: not a canonicalizer");
    }

    #[test]
    fn a_dir_read_from_json_is_keyed_like_one_built_here() {
        let read: Dir = serde_json::from_str("\"/repo/wt/\"").unwrap();
        assert_eq!(read, Dir::new("/repo/wt"));
    }
}
