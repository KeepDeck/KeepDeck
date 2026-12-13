//! The window's frame on disk, behind [`FrameStore`]: one small file of its
//! own in KeepDeck's home, written atomically, so it holds the old frame or
//! the new one, never half of either.
//!
//! Its form, version 1:
//!
//! ```text
//! {"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}
//! ```
//!
//! A field it lacks reads as its default: no `v` is version 1, no `rect` is
//! no frame kept, no `fullscreen` is out of it.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use keepdeck_fs::write_atomic;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::LOG;
use crate::domain::frame::{Frame, Rect};
use crate::domain::port::{FrameStore, NotSaved};

/// The frame's file in KeepDeck's home.
pub const WINDOW_FILE: &str = "window.json";

/// The version this build writes, and the newest it reads.
const FORMAT: u64 = 1;

#[derive(Serialize, Deserialize)]
struct OnDisk {
    #[serde(default = "first_version")]
    v: u64,
    #[serde(default)]
    rect: Option<RectOnDisk>,
    #[serde(default)]
    fullscreen: bool,
}

/// A file with no version was written before there were versions.
fn first_version() -> u64 {
    1
}

#[derive(Serialize, Deserialize)]
struct RectOnDisk {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The frame in `bytes`, or why it is none this build reads — for the log
/// alone: not the frame's form, of any version, or written by a newer
/// KeepDeck.
fn decode(bytes: &[u8]) -> Result<Frame, String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !value.is_object() {
        return Err("not an object".into());
    }
    let version = match value.get("v") {
        None => first_version(),
        Some(v) => v.as_u64().ok_or_else(|| format!("no version: {v}"))?,
    };
    if version > FORMAT {
        return Err(format!("version {version}, of a newer build"));
    }
    let on_disk: OnDisk = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let rect = on_disk.rect.map(|r| Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    });
    Ok(Frame {
        rect,
        fullscreen: on_disk.fullscreen,
    })
}

fn encode(frame: &Frame) -> Result<Vec<u8>, String> {
    let rect = frame.rect.map(|r| RectOnDisk {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    });
    let on_disk = OnDisk {
        v: FORMAT,
        rect,
        fullscreen: frame.fullscreen,
    };
    serde_json::to_vec(&on_disk).map_err(|e| e.to_string())
}

/// The frame stored at `path`.
pub struct FrameFile {
    path: PathBuf,
}

impl FrameFile {
    pub fn new(path: impl Into<PathBuf>) -> FrameFile {
        FrameFile { path: path.into() }
    }
}

impl FrameStore for FrameFile {
    /// No file is no frame kept. A file that cannot be read, is not the
    /// frame's form or was written by a newer KeepDeck is none kept either —
    /// said in the log.
    fn load(&self) -> Option<Frame> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(e) => {
                log::warn!(target: LOG, "{} could not be read, so no frame is taken as kept: {e}", self.path.display());
                return None;
            }
        };
        match decode(&bytes) {
            Ok(frame) => Some(frame),
            Err(why) => {
                log::warn!(target: LOG, "{} holds no frame this build reads, so none is taken as kept: {why}", self.path.display());
                None
            }
        }
    }

    fn save(&self, frame: &Frame) -> Result<(), NotSaved> {
        let bytes = encode(frame).map_err(|why| NotSaved::NotEncoded { why })?;
        write_atomic(&self.path, &bytes).map_err(|e| NotSaved::NotWritten { why: e.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: Frame = Frame {
        rect: Some(Rect {
            x: 10.0,
            y: 20.0,
            width: 1000.0,
            height: 700.0,
        }),
        fullscreen: true,
    };

    /// The file `text` is written to, and its store.
    fn stored(text: &str) -> (tempfile::TempDir, FrameFile) {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(WINDOW_FILE);
        fs::write(&path, text).unwrap();
        (home, FrameFile::new(path))
    }

    #[test]
    fn with_no_file_no_frame_is_kept() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(FrameFile::new(home.path().join(WINDOW_FILE)).load(), None);
    }

    #[test]
    fn a_saved_frame_loads_back() {
        let home = tempfile::tempdir().unwrap();
        let store = FrameFile::new(home.path().join(WINDOW_FILE));
        store.save(&KEPT).unwrap();
        assert_eq!(store.load(), Some(KEPT));
        let windowed = Frame {
            rect: Some(Rect {
                x: -1500.5,
                y: 0.25,
                width: 800.0,
                height: 500.0,
            }),
            fullscreen: false,
        };
        store.save(&windowed).unwrap();
        assert_eq!(store.load(), Some(windowed));
    }

    #[test]
    fn a_frame_written_before_reads_back() {
        let text =
            r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}"#;
        assert_eq!(stored(text).1.load(), Some(KEPT));
    }

    #[test]
    fn a_field_the_file_lacks_reads_as_its_default() {
        let no_flag = r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0}}"#;
        assert_eq!(
            stored(no_flag).1.load(),
            Some(Frame {
                fullscreen: false,
                ..KEPT
            })
        );
        assert_eq!(
            stored(r#"{"v":1,"fullscreen":true}"#).1.load(),
            Some(Frame {
                rect: None,
                fullscreen: true
            })
        );
        let no_version =
            r#"{"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}"#;
        assert_eq!(stored(no_version).1.load(), Some(KEPT));
    }

    #[test]
    fn a_file_not_of_the_frame_s_form_is_no_frame_kept() {
        assert_eq!(stored("not json").1.load(), None);
        assert_eq!(stored("[1,2]").1.load(), None);
        assert_eq!(
            stored("[1,null,true]").1.load(),
            None,
            "the fields in a row are no frame"
        );
        assert_eq!(stored(r#"{"v":1,"rect":{"x":"left"}}"#).1.load(), None);
    }

    #[test]
    fn a_file_of_a_newer_build_is_no_frame_kept() {
        let text =
            r#"{"v":2,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}"#;
        assert_eq!(stored(text).1.load(), None);
    }

    #[test]
    fn a_frame_that_could_not_be_written_is_said_not_written() {
        let home = tempfile::tempdir().unwrap();
        let not_a_folder = home.path().join("not-a-folder");
        fs::write(&not_a_folder, "").unwrap();
        let saved = FrameFile::new(not_a_folder.join(WINDOW_FILE)).save(&KEPT);
        assert!(
            matches!(saved, Err(NotSaved::NotWritten { .. })),
            "{saved:?}"
        );
    }

    #[test]
    fn the_text_written_is_version_1() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(WINDOW_FILE);
        FrameFile::new(&path).save(&KEPT).unwrap();
        let text =
            r#"{"v":1,"rect":{"x":10.0,"y":20.0,"width":1000.0,"height":700.0},"fullscreen":true}"#;
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }
}
