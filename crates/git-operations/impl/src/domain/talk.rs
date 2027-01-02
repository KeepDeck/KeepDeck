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
    Author, Decided, Draft, Failure, Given, Mark, Said, Talk, ThreadAction, ThreadStatus,
};
use serde::Serialize;

/// A text of a row that has been given in part: which one, and how far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    text: usize,
    byte: usize,
}

/// One message, decision or draft, or the next part of it.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    #[serde(skip_serializing_if = "Option::is_none")]
    thread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<&'static str>,
    /// The round whose code the place and the quotation are from.
    #[serde(skip_serializing_if = "Option::is_none")]
    place_round: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    outdated: bool,
    /// Its author deleted the message. Every part says so, or one that goes on
    /// with a text deleted since would pass for its end.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    deleted: bool,
    /// Left out of a later part. The fields above say what goes on.
    #[serde(flatten)]
    facts: Option<Facts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset: Option<usize>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    explanation: Option<String>,
}

#[derive(Serialize)]
struct Facts {
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    round: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<ThreadStatus>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    reply: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    replies: Option<u32>,
    #[serde(flatten)]
    place: Option<Place>,
}

#[derive(Serialize)]
struct Place {
    #[serde(flatten)]
    name: Name,
    side: Pane,
    lines: [u32; 2],
}

#[derive(Clone, Copy)]
enum Text {
    Body,
    Quote,
    Explanation,
}

impl Text {
    /// The bytes that the key, its quotes, colon and comma take in JSON.
    fn frame(self) -> usize {
        6 + match self {
            Self::Body => "body".len(),
            Self::Quote => "quote".len(),
            Self::Explanation => "explanation".len(),
        }
    }

    fn put(self, item: &mut Item, text: &str) {
        *match self {
            Self::Body => &mut item.body,
            Self::Quote => &mut item.quote,
            Self::Explanation => &mut item.explanation,
        } = Some(text.to_owned());
    }
}

struct Row {
    item: Item,
    texts: Vec<(Text, String)>,
}

/// As many rows as fit into `room` bytes of JSON, and where the rest starts.
/// Only the first row is ever divided, and it always moves on. `size` gives
/// the bytes of an item without its texts.
fn fill(
    rows: Vec<Row>,
    mut cut: Option<Cut>,
    room: usize,
    size: impl Fn(&Item) -> usize,
) -> (Vec<Item>, usize, Option<Cut>) {
    let mut given = Vec::new();
    let mut left = room;
    for (n, row) in rows.into_iter().enumerate() {
        let from = cut.take();
        let mut item = row.item;
        if let Some(from) = from {
            item.facts = None;
            item.offset = Some(from.byte);
        }
        let skipped = from.map_or(0, |from| from.text);
        let rest: Vec<(usize, Text, usize, &str)> = (row.texts.iter().enumerate())
            .skip(skipped)
            .map(|(at, (key, text))| {
                let byte = from.filter(|_| at == skipped).map_or(0, |from| from.byte);
                (at, *key, byte, text.get(byte..).unwrap_or(""))
            })
            .collect();
        let full = |key: Text, text: &str| key.frame() + text.chars().map(cost).sum::<usize>();
        let frame = size(&item) + 1;
        let texts: usize = rest.iter().map(|&(_, key, _, text)| full(key, text)).sum();
        let whole = frame + texts;
        if n > 0 && whole > left {
            return (given, n, None);
        }
        // The mark of a divided row takes its place too.
        let mut space = left.saturating_sub(frame + if whole > left { 12 } else { 0 });
        for (at, key, byte, text) in rest {
            if full(key, text) <= space {
                space -= full(key, text);
                key.put(&mut item, text);
                continue;
            }
            space = space.saturating_sub(key.frame());
            let mut end = 0;
            for c in text.chars() {
                if cost(c) > space && (end > 0 || at > skipped) {
                    break;
                }
                space = space.saturating_sub(cost(c));
                end += c.len_utf8();
            }
            if end > 0 {
                key.put(&mut item, &text[..end]);
            }
            item.cut = true;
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

fn author(author: &Author, reader: &Author) -> String {
    match author {
        _ if author == reader => "you".into(),
        Author::User => "user".into(),
        Author::Agent { assignment_uuid } => assignment_uuid.clone(),
    }
}

/// Where the thread stands in the code of the round it was opened on, and the
/// quotation.
fn place(anchor: Option<Anchor>) -> Result<Option<(Place, String)>, Failure> {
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
    let place = Place {
        name: Name::from(&path),
        side,
        lines: [lines.lines.start, lines.lines.end],
    };
    Ok(Some((place, lines.excerpt.quote)))
}

fn said(said: Said, current: u32, reader: &Author) -> Result<Row, Failure> {
    let draft = said.message.revision;
    let (place, quote) = place(draft.anchor)?.unzip();
    let placed = said.placed.filter(|_| place.is_some());
    let item = Item {
        thread: Some(draft.thread_id),
        message: Some(draft.message.message_id),
        version: said.version,
        place_round: placed,
        outdated: placed.is_some_and(|round| round < current),
        deleted: said.message.deleted,
        facts: Some(Facts {
            author: Some(author(&said.message.author, reader)),
            round: draft.round,
            status: Some(said.status),
            reply: draft.is_reply,
            replies: Some(said.replies).filter(|&count| count > 0),
            place,
        }),
        ..Item::default()
    };
    let mut texts = vec![(Text::Body, draft.body)];
    texts.extend(
        quote
            .filter(|_| said.quoted)
            .map(|quote| (Text::Quote, quote)),
    );
    Ok(Row { item, texts })
}

fn decided(decided: Decided, reader: &Author) -> Row {
    let made = decided.decision;
    let (action, why) = match made.action {
        ThreadAction::Ready => ("ready", None),
        ThreadAction::Accept => ("accept", None),
        ThreadAction::Resolve => ("resolve", None),
        ThreadAction::Reopen => ("reopen", None),
        ThreadAction::Return { explanation } => ("return", Some(explanation)),
    };
    let item = Item {
        thread: Some(made.thread_id),
        version: made.version,
        action: Some(action),
        facts: Some(Facts {
            author: Some(author(&made.author, reader)),
            round: made.current.number,
            status: Some(decided.status),
            reply: false,
            replies: None,
            place: None,
        }),
        ..Item::default()
    };
    let texts = why
        .map(|why| (Text::Explanation, why))
        .into_iter()
        .collect();
    Row { item, texts }
}

/// The items of one part and, unless it was the last, where to go on.
pub type Part<At> = (Vec<Item>, Option<At>);

pub fn talk(
    talk: Talk,
    reader: &Author,
    from: Given,
    cut: Option<Cut>,
    room: usize,
    size: impl Fn(&Item) -> usize,
) -> Result<Part<(Given, Option<Cut>)>, Failure> {
    let places: Vec<Given> = (talk.messages.iter().map(|m| m.at))
        .chain(talk.decisions.iter().map(|d| d.at))
        .collect();
    let current = talk.round;
    let rows = (talk.messages.into_iter().map(|m| said(m, current, reader)))
        .chain(talk.decisions.into_iter().map(|d| Ok(decided(d, reader))))
        .collect::<Result<Vec<_>, _>>()?;
    let (items, done, cut) = fill(rows, cut, room, size);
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

/// The caller's own private drafts from rounds that have passed. A reply has
/// no place of its own: its thread is public and tells where it stands.
pub fn drafts(
    drafts: Vec<Draft>,
    from: Option<Resume>,
    room: usize,
    size: impl Fn(&Item) -> usize,
) -> Result<Part<Resume>, Failure> {
    let skip = match &from {
        None => 0,
        // A draft discarded since then leaves no place to go on from.
        Some(from) => (drafts.iter())
            .position(|d| d.message.message_id == from.message)
            .ok_or(Failure::Conflict)?,
    };
    let mut ids = Vec::new();
    let mut rows = Vec::new();
    for draft in drafts.into_iter().skip(skip) {
        let (place, quote) = match draft.is_reply {
            true => (None, None),
            false => place(draft.anchor)?.unzip(),
        };
        let item = Item {
            thread: Some(draft.thread_id),
            message: Some(draft.message.message_id.clone()),
            version: draft.version,
            place_round: place.is_some().then_some(draft.round),
            outdated: place.is_some(),
            facts: Some(Facts {
                author: None,
                round: draft.round,
                status: None,
                reply: draft.is_reply,
                replies: None,
                place,
            }),
            ..Item::default()
        };
        let mut texts = vec![(Text::Body, draft.body)];
        texts.extend(quote.map(|quote| (Text::Quote, quote)));
        ids.push(draft.message.message_id);
        rows.push(Row { item, texts });
    }
    let (items, done, cut) = fill(rows, from.and_then(|from| from.cut), room, size);
    let next = (ids.into_iter().nth(done)).map(|message| Resume { message, cut });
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
                item: Item {
                    message: Some(n.to_string()),
                    ..Item::default()
                },
                texts: vec![
                    (Text::Body, texts[n].clone()),
                    (Text::Quote, texts[2 - n].clone()),
                ],
            };
            (0..3).map(row).collect::<Vec<_>>()
        };
        for room in [90, 400, 1000, 5000, 20_000] {
            let mut read = vec![[String::new(), String::new()]; 3];
            let (mut at, mut cut) = (0, None);
            while at < 3 {
                let rest = rows().into_iter().skip(at).collect();
                let size = |item: &Item| serde_json::to_string(item).unwrap().len();
                let (items, done, next) = fill(rest, cut, room, size);
                let sent = serde_json::to_string(&items).unwrap();
                assert!(sent.len() <= room + 2, "{room}: {sent}");
                for item in &items {
                    let n: usize = item.message.as_ref().unwrap().parse().unwrap();
                    // The offset is that of the first text in the part.
                    let mut offset = item.offset.unwrap_or(0);
                    for (part, text) in [&item.body, &item.quote].into_iter().zip(&mut read[n]) {
                        if let Some(part) = part {
                            assert_eq!(text.len(), std::mem::take(&mut offset));
                            text.push_str(part);
                        }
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
