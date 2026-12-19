//! Convert the common MCP catalog, result and hook envelopes into Codex values.
use crate::deck::{line, Deck};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
pub(super) fn catalog(tools: &Value) -> Option<Value> {
    let mut entries = BTreeMap::new();
    for tool in tools.as_array()? {
        let name = tool["name"].as_str()?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || !tool["inputSchema"].is_object()
            || entries.contains_key(name)
        {
            return None;
        }
        entries.insert(
            name,
            json!({"type":"function", "name":name,
            "inputSchema":tool["inputSchema"], "description":tool["description"].as_str()?}),
        );
    }
    if entries.is_empty() {
        return None;
    }
    Some(
        json!({"type":"namespace", "name":"keepdeck", "description":"KeepDeck tools for this pane",
        "tools":entries.into_values().collect::<Vec<_>>()}),
    )
}

// KeepDeck projects flat argument schemas. Ignore prose on an argument
// without dropping an argument whose name happens to be "description".
fn signature(tool: &Value) -> Value {
    let mut schema = tool["inputSchema"].clone();
    if let Some(fields) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        for field in fields.values_mut().filter_map(Value::as_object_mut) {
            field.remove("description");
        }
    }
    schema
}

// A rollout retains its original tool descriptions. Editorial changes do
// not change the callable interface. Both catalogs are sorted by name.
pub(super) fn compatible(saved: &Value, current: &Value) -> bool {
    let (Some(a), Some(b)) = (saved["tools"].as_array(), current["tools"].as_array()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(left, right)| {
            left["name"] == right["name"] && signature(left) == signature(right)
        })
}

pub(super) fn persisted(id: &str) -> Option<Value> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".codex")))?;
    stored(&home.join("sessions"), id)
}

// Rollout metadata is read-only. Multiple matching files are ambiguous.
fn stored(sessions: &Path, id: &str) -> Option<Value> {
    if uuid::Uuid::parse_str(id).ok()?.to_string() != id {
        return None;
    }
    let mut dirs = vec![sessions.to_owned()];
    for width in [4, 2, 2] {
        let mut next = Vec::new();
        for dir in dirs {
            for entry in fs::read_dir(dir).ok()? {
                let entry = entry.ok()?;
                let name = entry.file_name();
                let name = name.to_str()?;
                if name.len() == width
                    && name.bytes().all(|b| b.is_ascii_digit())
                    && entry.file_type().ok()?.is_dir()
                {
                    next.push(entry.path());
                }
            }
        }
        dirs = next;
    }
    let suffix = format!("-{id}.jsonl");
    let mut found = None;
    for day in dirs {
        for entry in fs::read_dir(day).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let name = name.to_str()?;
            if !name.starts_with("rollout-") || !name.ends_with(&suffix) {
                continue;
            }
            if found.is_some() || !entry.file_type().ok()?.is_file() {
                return None;
            }
            found = Some(entry.path());
        }
    }
    let record = line(fs::File::open(found?).ok()?)?;
    let payload = &record["payload"];
    if record["type"] != "session_meta" || payload["id"] != id || payload["thread_source"] != "user"
    {
        return None;
    }
    let mut groups = payload["dynamic_tools"]
        .as_array()?
        .iter()
        .filter(|v| v["name"] == "keepdeck");
    let ns = groups.next()?;
    if ns["type"] != "namespace" || groups.next().is_some() {
        return None;
    }
    catalog(&ns["tools"])
}

pub(super) fn result(reply: &Value) -> Option<Value> {
    let mut items = Vec::new();
    for part in reply["content"].as_array()? {
        match part["type"].as_str()? {
                "text" => items.push(json!({"type":"inputText","text":part["text"].as_str()?})),
                "image" => items.push(json!({"type":"inputImage","imageUrl":format!("data:{};base64,{}",part["mimeType"].as_str()?,part["data"].as_str()?)})),
                _ => {}
            }
    }
    Some(json!({"success":reply["isError"] != true,"contentItems":items}))
}

pub(super) fn status(deck: &Deck, thread: &str, event: &str, ask: bool) -> Option<String> {
    let mut payload = json!({"event":{"hook_event_name":event,"session_id":thread}});
    if ask {
        payload["reply"] = json!(uuid::Uuid::new_v4().to_string());
    }
    let answer = deck.post("agent.status", payload)?;
    let hook = &answer["hookSpecificOutput"];
    if hook["hookEventName"] != event {
        return None;
    }
    Some(hook["additionalContext"].as_str()?.to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollout_compatibility_checks_the_interface_but_allows_description_changes() {
        let saved =
            catalog(&json!([{"name":"inbox","description":"old","inputSchema":{}}])).unwrap();
        let mut current = saved.clone();
        current["tools"][0]["description"] = json!("new");
        assert!(compatible(&saved, &current));
        let mut with_arg = saved.clone();
        with_arg["tools"][0]["inputSchema"] =
            json!({"properties":{"description":{"type":"string","description":"old"}}});
        current = with_arg.clone();
        current["tools"][0]["inputSchema"]["properties"]["description"]["description"] =
            json!("new");
        assert!(compatible(&with_arg, &current));
        current["tools"][0]["inputSchema"]["properties"]["description"]["type"] = json!("number");
        assert!(!compatible(&with_arg, &current));
        current["tools"][0]["inputSchema"] = json!({"required":["pane"]});
        assert!(!compatible(&saved, &current));
        current = saved.clone();
        current["tools"][0]["name"] = json!("send");
        assert!(!compatible(&saved, &current));
        current["tools"] = json!([]);
        assert!(!compatible(&saved, &current));
    }

    #[test]
    fn only_a_single_matching_user_rollout_can_restore_the_same_namespace() {
        let dir = tempfile::tempdir().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let tools = json!([{"name":"mail_inbox","description":"inbox","inputSchema":{}}]);
        let ns = catalog(&tools).unwrap();
        let day = dir.path().join("2026/01/02");
        fs::create_dir_all(&day).unwrap();
        let record = json!({"type":"session_meta","payload":{"id":id,"thread_source":"user","dynamic_tools":[ns]}});
        fs::write(
            day.join(format!("rollout-a-{id}.jsonl")),
            record.to_string(),
        )
        .unwrap();
        assert_eq!(stored(dir.path(), &id), Some(ns));
        fs::write(
            day.join(format!("rollout-b-{id}.jsonl")),
            record.to_string(),
        )
        .unwrap();
        assert!(stored(dir.path(), &id).is_none());
        assert!(catalog(&json!([tools[0], tools[0]])).is_none());
    }
}
