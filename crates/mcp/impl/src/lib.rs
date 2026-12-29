//! User-configured MCP servers. The host authenticates the terminal and
//! supplies its definitions. This feature owns their lifetime and sharing.
//! Built-in requests check their resource grant before releasing a reply.
mod domain;
mod infrastructure;

pub use domain::request::Grant as ResourceGrant;
pub use domain::{Definition, Failure};
pub use infrastructure::accounts::{directory, Access, Accounts, McpAccountState};
pub use infrastructure::login::{Logins, McpLoginRequest, McpLoginResult};
pub use infrastructure::request::{
    Execute, ProtectedCall, ProtectedTools, Request as BridgeRequest, WorkerRequest,
};
pub use infrastructure::{oauth, Connections, Lease};
