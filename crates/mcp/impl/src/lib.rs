//! User-configured MCP servers. The host authenticates the terminal and
//! supplies its definitions. This feature owns their lifetime and sharing.
mod domain;
mod infrastructure;

pub use infrastructure::accounts::{directory, Access, Accounts};
pub use domain::{Definition, Failure};
pub use infrastructure::{oauth, Connections, Lease};
