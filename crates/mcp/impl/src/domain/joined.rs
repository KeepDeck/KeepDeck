//! How the tools of several servers stand in one list, for a CLI that can be
//! told of only one server.

/// Between a server's name and its tool's. A library server's name never
/// holds a dot, so the first one is always the seam, whatever the tool is
/// called: `a` with `b_c` and `a_b` with `c` stay two tools.
const SEAM: char = '.';

/// What `tool` of `server` is called in the one list.
pub(crate) fn name(server: &str, tool: &str) -> String {
    format!("{server}{SEAM}{tool}")
}

/// The server and the tool a name from the list stands for.
pub(crate) fn parts(name: &str) -> Option<(&str, &str)> {
    name.split_once(SEAM)
}
