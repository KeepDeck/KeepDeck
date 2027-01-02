use super::super::notices::author;
use super::{publication::Scope, Facts};
use crate::domain::thread::{Current, Role};
use keepdeck_discussions_api::{Decision, Presentation, ReviewRound, ThreadAction};
use rusqlite::{params, Error, OptionalExtension, Result, Row, Transaction};

pub(super) fn decision(row: &Row<'_>) -> Result<Decision> {
    let action = match row.get::<_, String>("action")?.as_str() {
        "ready" => ThreadAction::Ready,
        "accept" if row.get("unchecked")? => ThreadAction::Resolve,
        "accept" => ThreadAction::Accept,
        "reopen" => ThreadAction::Reopen,
        "return" => ThreadAction::Return {
            explanation: row.get("explanation")?,
        },
        _ => return Err(Error::InvalidQuery),
    };
    Ok(Decision {
        current: ReviewRound {
            review_uid: row.get("review")?,
            number: row.get("round")?,
        },
        thread_id: row.get("thread")?,
        version: row.get("version")?,
        author: author(&row.get::<_, String>("author")?).ok_or(Error::InvalidQuery)?,
        action,
    })
}

/// The decision of an outer join, where a thread may have none.
pub(super) fn last_decision(row: &Row<'_>) -> Result<Option<Decision>> {
    row.get::<_, Option<u32>>("version")?
        .map(|_| decision(row))
        .transpose()
}

pub(super) fn inspect(
    tx: &Transaction<'_>,
    scope: &Scope<'_>,
    review: &str,
    thread: &str,
    key: &str,
) -> Result<Facts> {
    let workspace = &scope.target.resource.workspace;
    if let Some(replay)=tx.query_row(
        "SELECT d.*, r.workspace=?1 AND r.source=?2 AND t.presentation=?3 AND r.uid=?4 AS same_target
           FROM decisions d JOIN reviews r ON d.review=r.uid
           JOIN rounds t ON t.review=d.review AND t.number=d.round
          WHERE d.author=?5 AND d.request_key=?6",
        params![workspace,scope.source,scope.presentation,review,scope.author,key],
        |row| if row.get("same_target")? { decision(row).map(Some) } else {Ok(None)}
    ).optional()? {
        return Ok(Facts::Recorded(replay));
    }

    // With no code open there is none to match, only the round's number.
    let no_code = scope.target.presentation == Presentation::Unavailable;
    let root=tx.query_row(
        "SELECT t.number, m.author
           FROM messages m JOIN reviews r ON r.uid=m.review
           JOIN published_versions v ON v.message=m.id
           JOIN rounds t ON t.review=r.uid AND t.number=(SELECT max(number) FROM rounds WHERE review=r.uid)
          WHERE r.workspace=?1 AND r.source=?2 AND (?6 OR t.presentation=?3) AND m.review=?4 AND m.thread=?5 AND m.is_reply=0",
        params![workspace,scope.source,scope.presentation,review,thread,no_code],
        |row|Ok((row.get(0)?,row.get::<_, String>(1)?))
    ).optional()?;
    let Some((round, root_key)) = root else {
        return Ok(Facts::Missing);
    };
    let last = last_of(tx, review, thread)?;
    let actor = author(scope.author).ok_or(Error::InvalidQuery)?;
    let root_author = author(&root_key).ok_or(Error::InvalidQuery)?;
    let role = Role::for_thread(
        &scope.target.resource.source,
        &actor,
        &root_author,
        root_key == scope.author,
    );
    Ok(Facts::Thread(Current {
        actor,
        role,
        round,
        last,
    }))
}

pub(super) fn last_of(
    tx: &Transaction<'_>,
    review: &str,
    thread: &str,
) -> Result<Option<Decision>> {
    last_through(tx, review, thread, u32::MAX)
}

/// The last decision up to a version, for a reading that began there.
pub(super) fn last_through(
    tx: &Transaction<'_>,
    review: &str,
    thread: &str,
    version: u32,
) -> Result<Option<Decision>> {
    tx.query_row(
        "SELECT * FROM decisions WHERE review=?1 AND thread=?2 AND version<=?3
          ORDER BY version DESC LIMIT 1",
        params![review, thread, version],
        decision,
    )
    .optional()
}

pub(super) fn record(tx: &Transaction<'_>, d: &Decision, actor: &str, key: &str) -> Result<()> {
    let (action, why) = match &d.action {
        ThreadAction::Ready => ("ready", None),
        ThreadAction::Return { explanation } => ("return", Some(explanation)),
        ThreadAction::Accept => ("accept", None),
        ThreadAction::Resolve => ("accept", None),
        ThreadAction::Reopen => ("reopen", None),
    };
    tx.execute(
        "INSERT INTO decisions(review,thread,round,version,author,request_key,action,explanation,unchecked)
                VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            d.current.review_uid,
            d.thread_id,
            d.current.number,
            d.version,
            actor,
            key,
            action,
            why,
            d.action == ThreadAction::Resolve
        ],
    )?;
    super::totals::decided(tx, d)
}
