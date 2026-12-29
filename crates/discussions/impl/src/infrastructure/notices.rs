//! The publication transaction creates the entire outbox. Only a separate
//! transaction by its intended recipient can dispatch or acknowledge a row.
use super::{rows::publication, unavailable, uuid, valid_uuid};
use crate::domain::{Facts, Presence};
use keepdeck_discussions_api::{
    Author, Delivery, DeliveryStatus, Failure, Notice, Operation, Reply, Request, ReviewLink,
    Target,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};
use std::collections::BTreeSet;

pub(super) fn author(key: &str) -> Option<Author> {
    match key.split_once(':')? {
        ("user", id) if valid_uuid(id) => Some(Author::User),
        ("agent", id) if valid_uuid(id) => Some(Author::Agent {
            assignment_uuid: id.into(),
        }),
        _ => None,
    }
}

pub(super) fn recipients(tx: &Transaction<'_>, publication: &str) -> Result<Vec<Author>> {
    let mut query = tx.prepare("SELECT recipient FROM notices WHERE publication=?1")?;
    let mut found = Vec::new();
    let mut rows = query.query([publication])?;
    while let Some(row) = rows.next()? {
        found.push(author(&row.get::<_, String>(0)?).ok_or(rusqlite::Error::InvalidQuery)?);
    }
    found.sort_unstable();
    Ok(found)
}

pub(super) fn enqueue(
    tx: &Transaction<'_>,
    operation: &Operation,
    result: &Reply,
    profile: &str,
    presence: impl Fn(&Target, &Author) -> Option<Presence>,
) -> std::result::Result<(), Failure> {
    let (
        Operation::Draft {
            target,
            request: Request::Publish { recipients, .. },
        },
        Reply::Publication(batch),
    ) = (operation, result)
    else {
        return Err(Failure::Unavailable);
    };
    let mut insert = tx
        .prepare("INSERT INTO notices(id,publication,recipient,status) VALUES(?1,?2,?3,?4)")
        .map_err(unavailable)?;
    for recipient in recipients.iter().collect::<BTreeSet<_>>() {
        let key = match recipient {
            Author::User => format!("user:{profile}"),
            Author::Agent { assignment_uuid } if valid_uuid(assignment_uuid) => {
                format!("agent:{assignment_uuid}")
            }
            _ => return Err(Failure::Invalid),
        };
        let status = match presence(target, recipient).ok_or(Failure::Denied)? {
            Presence::Ready => "pending",
            Presence::Stopped => "stopped",
        };
        insert
            .execute(params![uuid(), batch.id, key, status])
            .map_err(unavailable)?;
    }
    Ok(())
}

pub(super) fn inspect(
    tx: &Transaction<'_>,
    target: &Target,
    source: &str,
    presentation: &str,
    caller: &str,
    request: &Request,
) -> Result<Facts> {
    let workspace = &target.resource.workspace;
    if let Request::Open { link } = request {
        // The link identifies the original publication. Resolve its own
        // presentation after checking the recipient and current work.
        let original: Option<String> = tx
            .query_row(
                "SELECT s.presentation FROM notices n
             JOIN publications p ON n.publication=p.id
             JOIN rounds s ON s.review=p.review AND s.number=p.round
             JOIN reviews r ON r.uid=p.review
             WHERE n.recipient=?1 AND p.id=?2 AND r.uid=?3 AND r.workspace=?4 AND r.source=?5",
                params![
                    caller,
                    link.publication_id,
                    link.review_uid,
                    workspace,
                    source
                ],
                |row| row.get(0),
            )
            .optional()?;
        let Some(original) = original else {
            return Ok(Facts::Linked {
                changed: false,
                messages: Vec::new(),
            });
        };
        let saved = Target {
            resource: target.resource.clone(),
            presentation: serde_json::from_str(&original)
                .map_err(|_| rusqlite::Error::InvalidQuery)?,
        };
        let Facts::Published(messages, _) = publication::read(
            tx,
            &saved,
            source,
            &original,
            &link.review_uid,
            Some(&link.publication_id),
        )?
        else {
            return Err(rusqlite::Error::InvalidQuery);
        };
        return Ok(Facts::Linked {
            changed: original != presentation,
            messages,
        });
    }
    let (publisher, batch) = match request {
        Request::Deliveries { publication_id } => (true, Some(publication_id)),
        Request::Deliver { publication_id, .. } => (false, Some(publication_id)),
        Request::Inbox => (false, None),
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let mut query = tx.prepare(
        "SELECT n.id,p.review,p.id,a.number,p.round,n.recipient,n.status,s.presentation
         FROM notices n JOIN publications p ON n.publication=p.id
         JOIN public_reviews a ON a.review=p.review
         JOIN reviews r ON r.uid=p.review
         JOIN rounds s ON s.review=p.review AND s.number=p.round
         WHERE r.workspace=?1 AND r.source=?2 AND (?3 IS NULL OR p.id=?3)
           AND ((?4 AND p.author=?5) OR (NOT ?4 AND n.recipient=?5))
         ORDER BY n.rowid",
    )?;
    let mut rows = query.query(params![workspace, source, batch, publisher, caller])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let status = match row.get::<_, String>(6)?.as_str() {
            "pending" => DeliveryStatus::Pending,
            "stopped" => DeliveryStatus::Stopped,
            "refused" => DeliveryStatus::Refused,
            "delivered" => DeliveryStatus::Delivered,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        items.push(Delivery {
            notice: Notice {
                id: row.get(0)?,
                number: row.get(3)?,
                round: row.get(4)?,
                link: ReviewLink {
                    workspace: workspace.clone(),
                    review_uid: row.get(1)?,
                    publication_id: row.get(2)?,
                },
            },
            recipient: author(&row.get::<_, String>(5)?).ok_or(rusqlite::Error::InvalidQuery)?,
            status,
            changed: row.get::<_, String>(7)? != presentation,
        });
    }
    Ok(Facts::Deliveries(items))
}

pub(super) fn record(
    tx: &Transaction<'_>,
    item: Delivery,
    caller: &str,
) -> std::result::Result<Reply, Failure> {
    let status = match item.status {
        DeliveryStatus::Delivered => "delivered",
        DeliveryStatus::Refused => "refused",
        _ => return Err(Failure::Unavailable),
    };
    if tx
        .execute(
            "UPDATE notices SET status=?3 WHERE id=?1 AND recipient=?2 AND status!='delivered'",
            params![item.notice.id, caller, status],
        )
        .map_err(unavailable)?
        != 1
    {
        return Err(Failure::Unavailable);
    }
    Ok(Reply::Delivery(item))
}
