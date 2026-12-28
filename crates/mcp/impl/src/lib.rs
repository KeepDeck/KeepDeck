//! User-configured MCP servers. The host authenticates the terminal and
//! supplies its definitions. This feature owns their lifetime and sharing.
mod domain;
mod infrastructure;

pub use domain::{Definition, Failure};
pub use infrastructure::accounts::{directory, Access, Accounts, McpAccountState};
pub use infrastructure::login::{Logins, McpLoginRequest, McpLoginResult};
pub use infrastructure::{oauth, Connections, Lease};
