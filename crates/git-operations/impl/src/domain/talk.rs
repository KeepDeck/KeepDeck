//! Hand a discussion to an agent in parts of a bounded size. A row names its
//! thread and message, so equal texts are told apart. A text too long for one
//! part is divided, and the next part goes on from that byte.
use super::{
    reading::{cost, Name},
    review::Pane,
    wire::GitName,
};
use keepdeck_discussions_api::{
    anchor::{Anchor, Side},
    Author, Decided, Draft, Failure, Given, Mark, Said, Talk, ThreadAction,
};
use serde_json::{json, Value};

/// A text of a row that has been given in part: which one, and how far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    text: usize,
    byte: usize,
}

struct Row {
    facts: Value,
    /// Enough to go on with a row whose facts were in the part before.
    name: Value,
    texts: Vec<(&'static str, String)>,
}

/// As many rows as fit into `room` bytes of JSON, and where the rest starts.
/// Only the first row is ever divided, and it always moves on.
fn fill(rows: Vec<Row>, mut cut: Option<Cut>, room: usize) -> (Vec<Value>, usize, Option<Cut>) {
    let mut given: Vec<Value> = Vec::new();
    let mut left = room;
    for (n, row) in rows.into_iter().enumerate() {
        let from = cut.take();
        let mut item = if from.is_some() { row.name } else { row.facts };
        if let Some(from) = from {
            item["offset"] = json!(from.byte);
        }
        let skipped = from.map_or(0, |from| from.text);
        let texts = || {
            row.texts
                .iter()
                .enumerate()
                .skip(skipped)
                .map(|(at, (key, text))| {
                    let byte = from
                        .filter(|from| from.text == at)
                        .map_or(0, |from| from.byte);
                    (at, *key, byte, text.get(byte..).unwrap_or(""))
                })
        };
        // A key, its quotes, colon and comma.
        let size = |key: &str, text: &str| key.len() + 6 + text.chars().map(cost).sum::<usize>();
        let frame = item.to_string().len() + 1;
        let whole = frame
            + texts()
                .map(|(_, key, _, text)| size(key, text))
                .sum::<usize>();
        if n > 0 && whole > left {
            return (given, n, None);
        }
        // The mark of a divided row takes its place too.
        let mut space = left.saturating_sub(frame + if whole > left { 12 } else { 0 });
        for (at, key, byte, text) in texts() {
            let full = size(key, text);
            if full <= space {
                item[key] = json!(text);
                space -= full;
                continue;
            }
            space = space.saturating_sub(size(key, ""));
            let mut end = 0;
            for c in text.chars() {
                if cost(c) > space && (end > 0 || at > skipped) {
                    break;
                }
                space = space.saturating_sub(cost(c));
                end += c.len_utf8();
            }
            if end > 0 {
                item[key] = json!(&text[..end]);
            }
            item["cut"] = json!(true);
            given.push(item);
            let cut = Cut {
                text: at,
                byte: byte + end,
            };
            return (given, n, Some(cut));
        }
        left = left.saturating_sub(whole);
        given.push(item);
    }
    let all = given.len();
    (given, all, None)
}

fn author(author: &Author, reader: &Author) -> Value {
    match author {
        _ if author == reader => json!("you"),
        Author::User => json!("user"),
        Author::Agent { assignment_uuid } => json!(assignment_uuid),
    }
}

/// Where the thread stands in the code it was written on, and the quotation.
fn place(facts: &mut Value, anchor: Option<Anchor>) -> Result<Option<String>, Failure> {
    let lines = match anchor {
        None => return Ok(None),
        Some(Anchor::GitV1(lines)) => lines,
        Some(_) => return Err(Failure::Unavailable),
    };
    let (side, file) = match lines.side {
        Side::Before => (Pane::Before, lines.before),
        Side::After => (Pane::After, lines.after),
    };
    let path: GitName = file.ok_or(Failure::Unavailable)?.path.into();
    let name = json!(Name::from(&path));
    for (key, value) in name.as_object().into_iter().flatten() {
        facts[key] = value.clone();
    }
    facts["side"] = json!(side);
    facts["lines"] = json!([lines.lines.start, lines.lines.end]);
    Ok(Some(lines.excerpt.quote))
}

fn said(said: Said, reader: &Author) -> Result<Row, Failure> {
    let draft = said.message.revision;
    let name = json!({"thread":draft.thread_id,"message":draft.message.message_id});
    let mut facts = name.clone();
    facts["author"] = author(&said.message.author, reader);
    facts["round"] = json!(draft.round);
    facts["status"] = json!(said.status);
    facts["version"] = json!(said.version);
    if draft.is_reply {
        facts["reply"] = json!(true);
    }
    if said.replies > 0 {
        facts["replies"] = json!(said.replies);
    }
    let quote = place(&mut facts, draft.anchor)?.filter(|_| said.quoted);
    let mut texts = vec![("body", draft.body)];
    texts.extend(quote.map(|quote| ("quote", quote)));
    Ok(Row { facts, name, texts })
}

fn decided(decided: Decided, reader: &Author) -> Row {
    let made = decided.decision;
    let (action, why) = match made.action {
        ThreadAction::Ready => ("ready", None),
        ThreadAction::Accept => ("accept", None),
        ThreadAction::Reopen => ("reopen", None),
        ThreadAction::Return { explanation } => ("return", Some(explanation)),
    };
    let name = json!({"thread":made.thread_id,"version":made.version,"action":action});
    let mut facts = name.clone();
    facts["author"] = author(&made.author, reader);
    facts["round"] = json!(made.current.number);
    facts["status"] = json!(decided.status);
    let texts = why.map(|why| ("explanation", why)).into_iter().collect();
    Row { facts, name, texts }
}

/// One part of a discussion and, unless it was the last, where to go on.
pub fn talk(
    talk: Talk,
    reader: &Author,
    from: Given,
    cut: Option<Cut>,
    room: usize,
) -> Result<(Vec<Value>, Option<(Given, Option<Cut>)>), Failure> {
    let places: Vec<Given> = (talk.messages.iter().map(|m| m.at))
        .chain(talk.decisions.iter().map(|d| d.at))
        .collect();
    let rows = (talk.messages.into_iter().map(|m| said(m, reader)))
        .chain(talk.decisions.into_iter().map(|d| Ok(decided(d, reader))))
        .collect::<Result<Vec<_>, _>>()?;
    let (items, done, cut) = fill(rows, cut, room);
    let given = done.checked_sub(1).map_or(from, |last| places[last]);
    let rest = cut.is_some() || done < places.len() || talk.more;
    Ok((items, rest.then_some((given, cut))))
}

/// Where a list of drafts goes on: at this message, if it is still there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resume {
    pub message: String,
    pub cut: Option<Cut>,
}

/// The caller's own private drafts, with the place and text they had.
pub fn drafts(
    drafts: Vec<Draft>,
    from: Option<Resume>,
    room: usize,
) -> Result<(Vec<Value>, Option<Resume>), Failure> {
    let skip = match &from {
        None => 0,
        // A draft discarded since then leaves no place to go on from.
        Some(from) => (drafts
            .iter()
            .position(|d| d.message.message_id == from.message))
        .ok_or(Failure::Conflict)?,
    };
    let (ids, rows): (Vec<_>, Vec<_>) = (drafts.into_iter().skip(skip))
        .map(|draft| {
            let id = draft.message.message_id;
            let name = json!({"message":id,"version":draft.version});
            let mut facts = name.clone();
            facts["thread"] = json!(draft.thread_id);
            facts["round"] = json!(draft.round);
            if draft.is_reply {
                facts["reply"] = json!(true);
            }
            let quote = place(&mut facts, draft.anchor)?;
            let mut texts = vec![("body", draft.body)];
            texts.extend(quote.map(|quote| ("quote", quote)));
            Ok((id, Row { facts, name, texts }))
        })
        .collect::<Result<Vec<_>, Failure>>()?
        .into_iter()
        .unzip();
    let (items, done, cut) = fill(rows, from.and_then(|from| from.cut), room);
    let next = ids
        .into_iter()
        .nth(done)
        .map(|message| Resume { message, cut });
    Ok((items, next))
}

/// A mark as one word, so that an agent can keep it across sessions.
pub fn mark(mark: Mark) -> String {
    format!("{}.{}.{}", mark.round, mark.message, mark.decision)
}

pub fn marked(word: &str) -> Option<Mark> {
    let mut parts = word.split('.');
    let mark = Mark {
        round: parts.next()?.parse().ok()?,
        message: parts.next()?.parse().ok()?,
        decision: parts.next()?.parse().ok()?,
    };
    (parts.next().is_none() && mark.message >= 0).then_some(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divided_texts_come_back_whole_and_every_part_fits() {
        let texts = [
            "é\"\u{1}\u{1f600}\n".repeat(300),
            "q\\".repeat(700),
            "short".into(),
        ];
        let rows = || {
            let row = |n: usize| Row {
                facts: json!({"message":n,"path":"a"}),
                name: json!({"message":n}),
                texts: vec![("body", texts[n].clone()), ("quote", texts[2 - n].clone())],
            };
            (0..3).map(row).collect::<Vec<_>>()
        };
        for room in [90, 400, 1000, 5000, 20_000] {
            let mut read = vec![[String::new(), String::new()]; 3];
            let (mut at, mut cut) = (0, None);
            while at < 3 {
                let rest = rows().into_iter().skip(at).collect();
                let (items, done, next) = fill(rest, cut, room);
                assert!(
                    json!(items).to_string().len() <= room + 2,
                    "{room}: {items:?}"
                );
                for item in &items {
                    let n = item["message"].as_u64().unwrap() as usize;
                    let goes_on = item.get("offset").and_then(Value::as_u64);
                    let quote_goes_on = goes_on.is_some() && item.get("body").is_none();
                    for (key, text) in ["body", "quote"].into_iter().zip(&mut read[n]) {
                        let Some(part) = item.get(key).and_then(Value::as_str) else {
                            continue;
                        };
                        let first = (key == "quote") == quote_goes_on;
                        let offset = goes_on.filter(|_| first).unwrap_or(0);
                        assert_eq!(text.len() as u64, offset);
                        text.push_str(part);
                    }
                }
                assert!(done > 0 || next != cut, "it moves on");
                (at, cut) = (at + done, next);
            }
            for (n, [body, quote]) in read.iter().enumerate() {
                assert_eq!((body, quote), (&texts[n], &texts[2 - n]), "{room}");
            }
        }
    }
}
