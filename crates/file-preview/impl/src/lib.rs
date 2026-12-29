//! File previews use a fresh descriptor walk on each request. Nothing from
//! the document survives a request in the host.
pub mod domain;
pub mod infrastructure;
