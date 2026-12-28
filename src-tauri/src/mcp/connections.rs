//! The host's messages for library failures. No credentials or commands
//! from the underlying transport are included in replies.
pub(crate) use keepdeck_mcp_connections::{Connections, Definition, Failure, Lease};

/// Which of its pane's library servers a connection is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Library {
    Server(String),
    /// All of them as one, for a CLI that can be told of only one.
    Joined,
}

pub(crate) fn message(failure: Failure) -> &'static str {
    match failure {
        Failure::InvalidIdentity => "Missing or repeated MCP terminal identity",
        Failure::InvalidName => "Missing or repeated MCP server name",
        Failure::Closed => "MCP terminal closed",
        Failure::Unavailable => "MCP server is unavailable for this terminal",
        Failure::Unsupported => "Method not found",
        Failure::Timeout => "MCP request timed out",
        Failure::StartupTimeout => "MCP startup timed out",
        Failure::List => "Cannot list MCP tools",
        Failure::InvalidRequest => "Invalid MCP tool request",
        Failure::Call => "MCP tool request failed",
        Failure::Lost => "MCP server stopped during the request; the next request starts it again",
        Failure::InvalidResult => "Invalid MCP tool result",
        Failure::Directory => "Missing MCP directory",
        Failure::Launch => "Cannot launch MCP server",
        Failure::Initialize => "MCP server did not initialize",
        Failure::HttpClient => "Cannot create MCP HTTP client",
        Failure::HeaderName => "Invalid MCP header name",
        Failure::HeaderValue => "Invalid MCP header value",
        Failure::SignInRequired => "Open this server in the KeepDeck MCP library and sign in again",
        Failure::HttpInitialize => "MCP HTTP server did not initialize",
    }
}
