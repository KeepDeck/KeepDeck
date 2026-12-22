//! The ledger at work: the machine's handler, its store and the way old stores
//! are brought to the schema.

pub mod ledger;
mod legacy_migration;
mod migrations;
pub mod store;
