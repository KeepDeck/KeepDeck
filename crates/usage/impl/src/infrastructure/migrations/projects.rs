//! Schema 6: where a store said workspace of a place, it says project.
//!
//! ONLY THE NAMES OF THREE KEYS CHANGE. Every value stays as it is written,
//! ids of both forms included, and so do the keys a newer build may have
//! added. A place that cannot be read stays as it came: it is the only
//! record of what it was.
//!
//! A place lies in a bucket, in an unread end, and inside what was set aside:
//! in a batch as an object, in a bucket as the text that stood there.

use std::fmt;

use keepdeck_sqlite::Result;
use rusqlite::{params, Transaction};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;

use crate::domain::model::Place;

const RENAMED: [(&str, &str); 3] = [("workspaceId", "projectId"), ("workspaceName", "projectName"), ("workspaceCwd", "projectCwd")];

/// Bring every place of the store to the new keys, inside `tx`.
pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    rewrite(tx, "SELECT rowid, place FROM bucket", "UPDATE bucket SET place = ?2 WHERE rowid = ?1", place)?;
    rewrite(tx, "SELECT session, place FROM unread_end", "UPDATE unread_end SET place = ?2 WHERE session = ?1", place)?;
    let aside = "UPDATE set_aside SET raw = ?2 WHERE id = ?1";
    rewrite(tx, "SELECT id, raw FROM set_aside WHERE reason = 'batch'", aside, batch)?;
    rewrite(tx, "SELECT id, raw FROM set_aside WHERE reason = 'bucket'", aside, bucket)?;
    Ok(())
}

/// Write `update` of each row of `select` whose text `to` changes. One that is
/// no text is left alone.
fn rewrite(tx: &Transaction<'_>, select: &str, update: &str, to: fn(&str) -> Option<String>) -> Result<()> {
    let mut changed: Vec<(i64, String)> = Vec::new();
    let mut held = tx.prepare(select)?;
    let mut rows = held.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(new) = row.get_ref(1)?.as_str().ok().and_then(to) {
            changed.push((row.get(0)?, new));
        }
    }
    let mut update = tx.prepare(update)?;
    for (id, new) in changed {
        update.execute(params![id, new])?;
    }
    Ok(())
}

/// A place with the new keys; none where there is nothing to rename, or it
/// would not be read then.
fn place(text: &str) -> Option<String> {
    let mut members = Members::of(text)?;
    let mut renamed = false;
    for (key, _) in &mut members.0 {
        if let Some((_, to)) = RENAMED.iter().find(|(from, _)| from == key) {
            *key = (*to).to_string();
            renamed = true;
        }
    }
    let new = renamed.then(|| members.written())?;
    serde_json::from_str::<Place>(&new).ok()?;
    Some(new)
}

/// A batch that was set aside: its place is an object.
fn batch(raw: &str) -> Option<String> {
    with_place(raw, |held| RawValue::from_string(place(held)?).ok())
}

/// A bucket that was set aside: its place is a string that holds the text.
fn bucket(raw: &str) -> Option<String> {
    with_place(raw, |held| {
        let text: String = serde_json::from_str(held).ok()?;
        RawValue::from_string(serde_json::to_string(&place(&text)?).ok()?).ok()
    })
}

/// `raw` with its `place` as `to` makes it, and the rest as it is written.
fn with_place(raw: &str, to: impl Fn(&str) -> Option<Box<RawValue>>) -> Option<String> {
    let mut members = Members::of(raw)?;
    let (_, held) = members.0.iter_mut().find(|(key, _)| key == "place")?;
    *held = to(held.get())?;
    Some(members.written())
}

/// An object's members in the order they are written, each value as it is
/// written.
struct Members(Vec<(String, Box<RawValue>)>);

impl Members {
    /// None for what is no object.
    fn of(text: &str) -> Option<Members> {
        serde_json::from_str(text).ok()
    }

    fn written(&self) -> String {
        let members: Vec<String> = self.0.iter().map(|(key, value)| format!("{}:{}", serde_json::Value::from(key.as_str()), value.get())).collect();
        format!("{{{}}}", members.join(","))
    }
}

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Members;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Members, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }
        deserializer.deserialize_map(Read)
    }
}
