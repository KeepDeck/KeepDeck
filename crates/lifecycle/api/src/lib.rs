#![doc = include_str!("../README.md")]

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A session of the sessions machine — opaque here. Never reused within a
/// launch, and meaningless in the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, export_to = "lifecycle/", type = "number")]
pub struct SessionId(pub u64);
