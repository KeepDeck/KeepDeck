use keepdeck_discussions_api::{Author, DeliveryCounts, DeliveryReceipt, PublicationNotices};

pub(crate) const PAGE_SIZE: usize = 8;

/// The last recipient in a page belongs to this publication. User notices
/// sort last, so a page with a continuation always ends on an agent.
pub(crate) fn after<'a>(publication: &str, cursor: &'a str) -> Option<&'a str> {
    let (id, assignment) = cursor.split_once('/')?;
    (id == publication && assignment.len() == 36).then_some(assignment)
}

pub(crate) fn page(
    publication: &str,
    counts: Option<DeliveryCounts>,
    mut items: Vec<DeliveryReceipt>,
) -> PublicationNotices {
    let next = if items.len() > PAGE_SIZE {
        items.truncate(PAGE_SIZE);
        match &items[PAGE_SIZE - 1].recipient {
            Author::Agent { assignment_uuid } => Some(format!("{publication}/{assignment_uuid}")),
            Author::User => None,
        }
    } else {
        None
    };
    PublicationNotices {
        counts,
        items,
        next,
    }
}
