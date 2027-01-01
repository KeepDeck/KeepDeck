//! Run one Store on the host's serialized database worker. Access to the
//! workspace and source stays with the host's authority.
mod domain;
mod infrastructure;

pub use domain::recipients;
pub use domain::{implementer, supports_stored_review, Ack, Authority, Presence, Subject};
pub use infrastructure::Store;
