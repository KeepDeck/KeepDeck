//! The publication transaction creates the entire outbox. Only a separate
//! transaction by its intended recipient can dispatch or acknowledge a row.
use super::{count, rows::publication, unavailable, uuid, valid_uuid};
use crate::domain::{publication as report, Facts, Presence};
use keepdeck_discussions_api::{
    Author, Delivery, DeliveryCounts, DeliveryReceipt, DeliveryStatus, Failure, Notice,
    PublicationNotices, Reply, Request, ReviewLink, ReviewRound, Target,
};
use rusqlite::{params, OptionalExtension, Result, Transaction};
use std::collections::HashSet;

// The receiving mailbox retains at most 50 entries, including ordinary mail.
const RECENT_LINK_LIMIT: i64 = 50;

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

fn status(value: &str) -> Result<DeliveryStatus> {
    match value {
        "pending" => Ok(DeliveryStatus::Pending),
        "stopped" => Ok(DeliveryStatus::Stopped),
        "refused" => Ok(DeliveryStatus::Refused),
        "delivered" => Ok(DeliveryStatus::Delivered),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

/// Read the outbox for an already authorized publication. A publication
/// batch uses the same ID as its publication; a silent one has no rows.
pub(super) fn publication_report(
    tx: &Transaction<'_>,
    publication: &str,
    after: Option<&str>,
) -> std::result::Result<PublicationNotices, Failure> {
    let (counts, boundary) = match after {
        Some(cursor) => {
            let assignment = report::after(publication, cursor)
                .filter(|value| valid_uuid(value))
                .ok_or(Failure::Invalid)?;
            (None, format!("agent:{assignment}"))
        }
        None => {
            let counts = tx
                .query_row(
                    "SELECT count(CASE WHEN status='pending' THEN 1 END),
                            count(CASE WHEN status='stopped' THEN 1 END),
                            count(CASE WHEN status='refused' THEN 1 END),
                            count(CASE WHEN status='delivered' THEN 1 END)
                     FROM notices WHERE publication=?1",
                    [publication],
                    |row| {
                        Ok(DeliveryCounts {
                            pending: count(row, 0)?,
                            stopped: count(row, 1)?,
                            refused: count(row, 2)?,
                            delivered: count(row, 3)?,
                        })
                    },
                )
                .map_err(unavailable)?;
            (Some(counts), String::new())
        }
    };
    let mut query = tx
        .prepare(
            "SELECT recipient,status FROM notices
             WHERE publication=?1 AND recipient>?2 ORDER BY recipient LIMIT ?3",
        )
        .map_err(unavailable)?;
    let items = query
        .query_map(
            params![publication, boundary, (report::PAGE_SIZE + 1) as i64],
            |row| {
                Ok(DeliveryReceipt {
                    recipient: author(&row.get::<_, String>(0)?)
                        .ok_or(rusqlite::Error::InvalidQuery)?,
                    status: status(&row.get::<_, String>(1)?)?,
                })
            },
        )
        .map_err(unavailable)?
        .collect::<Result<Vec<_>>>()
        .map_err(unavailable)?;
    Ok(report::page(publication, counts, items))
}

pub(super) fn enqueue(
    tx: &Transaction<'_>,
    batch: &str,
    recipients: &[Author],
    profile: &str,
    presence: &[(&Author, Option<Presence>)],
) -> std::result::Result<(), Failure> {
    if presence.len() != recipients.len() {
        return Err(Failure::Denied);
    }
    let mut insert = tx
        .prepare("INSERT INTO notices(id,publication,recipient,status) VALUES(?1,?2,?3,?4)")
        .map_err(unavailable)?;
    let mut inserted = HashSet::with_capacity(recipients.len());
    for (recipient, &(resolved, status)) in recipients.iter().zip(presence) {
        if recipient != resolved {
            return Err(Failure::Denied);
        }
        let key = recipient_key(profile, recipient).ok_or(Failure::Invalid)?;
        let (stored_status, _) = queue_status(status.ok_or(Failure::Denied)?);
        if inserted.insert(recipient) {
            insert
                .execute(params![uuid(), batch, key, stored_status])
                .map_err(unavailable)?;
        }
    }
    Ok(())
}

fn recipient_key(profile: &str, recipient: &Author) -> Option<String> {
    match recipient {
        Author::User => Some(format!("user:{profile}")),
        Author::Agent { assignment_uuid } if valid_uuid(assignment_uuid) => {
            Some(format!("agent:{assignment_uuid}"))
        }
        Author::Agent { .. } => None,
    }
}

fn queue_status(presence: Presence) -> (&'static str, DeliveryStatus) {
    match presence {
        Presence::Ready => ("pending", DeliveryStatus::Pending),
        Presence::Stopped => ("stopped", DeliveryStatus::Stopped),
    }
}

pub(super) fn notify_request(
    tx: &Transaction<'_>,
    workspace: &str,
    source: &str,
    sender: &str,
    current: &ReviewRound,
    thread: Option<&str>,
    key: &str,
) -> Result<Facts> {
    let saved = tx
        .query_row(
            "SELECT b.id, b.message, b.review=?3 AND b.round=?4 AND r.workspace=?5 AND r.source=?6
                    AND b.thread IS ?7
           FROM notice_batches b JOIN reviews r ON r.uid=b.review
          WHERE b.author=?1 AND b.request_key=?2",
            params![
                sender,
                key,
                current.review_uid,
                current.number,
                workspace,
                source,
                thread
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((id, message, same)) = saved {
        if !same {
            return Ok(Facts::NotificationReplay(None));
        }
        let addressees = recipients(tx, &id)?;
        return Ok(Facts::NotificationReplay(Some((id, addressees, message))));
    }
    let public = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM public_reviews p
           JOIN reviews r ON r.uid=p.review JOIN rounds s ON s.review=r.uid
          WHERE r.workspace=?1 AND r.source=?2 AND r.uid=?3 AND s.number=?4
            AND (?5 IS NULL OR EXISTS(SELECT 1 FROM messages m
                  WHERE m.review=r.uid AND m.thread=?5 AND m.is_reply=0
                    AND m.visible_at IS NOT NULL AND m.round<=s.number)))",
        params![
            workspace,
            source,
            current.review_uid,
            current.number,
            thread
        ],
        |row| row.get::<_, bool>(0),
    )?;
    Ok(if public {
        Facts::NotificationRound
    } else {
        Facts::Missing
    })
}

pub(super) fn create_notification(
    tx: &Transaction<'_>,
    author: &str,
    current: &ReviewRound,
    thread: Option<&str>,
    key: &str,
    message: Option<&str>,
) -> std::result::Result<Reply, Failure> {
    let id = uuid();
    tx.execute(
        "INSERT INTO notice_batches(id,review,round,author,request_key,message,thread)
         VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![
            id,
            current.review_uid,
            current.number,
            author,
            key,
            message,
            thread
        ],
    )
    .map_err(unavailable)?;
    Ok(Reply::Notification { id })
}

pub(super) fn retry(
    tx: &Transaction<'_>,
    item: &Delivery,
    presence: Presence,
) -> std::result::Result<Reply, Failure> {
    let (stored_status, status) = queue_status(presence);
    if tx
        .execute(
            "UPDATE notices SET status=?2 WHERE id=?1 AND status IN ('stopped','refused')",
            params![item.notice.id, stored_status],
        )
        .map_err(unavailable)?
        != 1
    {
        return Err(Failure::Unavailable);
    }
    Ok(Reply::NotificationDelivery {
        id: item.notice.link.publication_id.clone(),
        recipient: item.recipient.clone(),
        status,
    })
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
    if matches!(request, Request::DeliveredNoticeIds) {
        let mut query = tx.prepare(
            "SELECT n.id FROM notices n INDEXED BY notices_by_recipient
               CROSS JOIN notice_batches b ON b.id=n.publication
               JOIN reviews r ON r.uid=b.review
              WHERE n.recipient=?3 AND n.status='delivered' AND r.workspace=?1 AND r.source=?2",
        )?;
        let ids = query
            .query_map(params![workspace, source, caller], |row| row.get(0))?
            .collect::<Result<_>>()?;
        return Ok(Facts::DeliveredNoticeIds(ids));
    }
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
    // Separate the recipient scan from both publication lookups. A single
    // OR across caller, author and publication lets SQLite start at every
    // review in the workspace, even for an empty inbox.
    let (from, filter, batch) = match request {
        Request::Inbox => (
            "notices n INDEXED BY notices_by_recipient CROSS JOIN notice_batches b",
            "n.recipient=?3",
            None,
        ),
        Request::MailInbox => (
            "notices n INDEXED BY notices_by_recipient CROSS JOIN notice_batches b",
            "n.recipient=?3 AND (
                n.status IN ('pending','stopped')
                OR (n.status='refused' AND b.publication IS NOT NULL)
                OR n.rowid IN (
                    SELECT old.rowid FROM notices old INDEXED BY notices_by_recipient
                      CROSS JOIN notice_batches batch ON batch.id=old.publication
                      JOIN reviews review ON review.uid=batch.review
                     WHERE old.recipient=?3 AND old.status='delivered'
                       AND review.workspace=?1 AND review.source=?2
                     ORDER BY old.rowid DESC LIMIT ?4
                )
            )",
            None,
        ),
        Request::Deliver { publication_id, .. } => (
            "notices n JOIN notice_batches b",
            "n.recipient=?3 AND n.publication=?4",
            Some(publication_id),
        ),
        Request::Deliveries { publication_id } => (
            "notices n JOIN notice_batches b",
            "b.author=?3 AND b.publication=?4",
            Some(publication_id),
        ),
        Request::NotificationDeliveries { notification_id } => (
            "notices n JOIN notice_batches b",
            "b.author=?3 AND b.id=?4 AND b.publication IS NULL",
            Some(notification_id),
        ),
        Request::RetryNotification {
            notification_id, ..
        } => (
            "notices n JOIN notice_batches b",
            "b.author=?3 AND b.id=?4 AND b.publication IS NULL AND n.recipient=?5",
            Some(notification_id),
        ),
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    let retrying = match request {
        Request::RetryNotification {
            recipient: Author::Agent { assignment_uuid },
            ..
        } if valid_uuid(assignment_uuid) => Some(format!("agent:{assignment_uuid}")),
        Request::RetryNotification { .. } => return Ok(Facts::Missing),
        _ => None,
    };
    let message = match request {
        Request::Inbox | Request::MailInbox | Request::Deliver { .. } => "b.message",
        _ => "NULL",
    };
    // Keep the sender's batch in recipient order. Inbox rows retain arrival order.
    let order = match request {
        Request::Deliveries { .. } | Request::NotificationDeliveries { .. } => {
            "(substr(n.recipient,1,5) <> 'user:'), n.recipient"
        }
        _ => "n.rowid",
    };
    let mut query = tx.prepare(&format!(
        "SELECT n.id,b.review,b.id,a.number,b.round,n.recipient,n.status,s.presentation,
                b.publication IS NULL,{message},b.thread
         FROM {from} ON n.publication=b.id
         JOIN public_reviews a ON a.review=b.review
         JOIN reviews r ON r.uid=b.review
         JOIN rounds s ON s.review=b.review AND s.number=b.round
         WHERE r.workspace=?1 AND r.source=?2 AND {filter}
         ORDER BY {order}"
    ))?;
    let mut rows = match (batch, retrying.as_deref()) {
        (Some(id), Some(recipient)) => {
            query.query(params![workspace, source, caller, id, recipient])?
        }
        (Some(id), None) => query.query(params![workspace, source, caller, id])?,
        (None, _) if matches!(request, Request::MailInbox) => {
            query.query(params![workspace, source, caller, RECENT_LINK_LIMIT])?
        }
        (None, _) => query.query(params![workspace, source, caller])?,
    };
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        let status = status(&row.get::<_, String>(6)?)?;
        items.push(Delivery {
            notice: Notice {
                id: row.get(0)?,
                number: row.get(3)?,
                round: row.get(4)?,
                review_link_only: row.get(8)?,
                message: row.get(9)?,
                thread_id: row.get(10)?,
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
    if retrying.is_some() {
        return Ok(items.pop().map_or(Facts::Missing, Facts::RetryNotice));
    }
    if matches!(request, Request::NotificationDeliveries { .. }) && items.is_empty() {
        return Ok(Facts::Missing);
    }
    if let Request::Deliveries { publication_id } = request {
        if items.is_empty()
            && !tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM publications p JOIN reviews r ON r.uid=p.review
                WHERE p.id=?1 AND p.author=?2 AND r.workspace=?3 AND r.source=?4)",
                params![publication_id, caller, workspace, source],
                |row| row.get::<_, bool>(0),
            )?
        {
            return Ok(Facts::Missing);
        }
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
