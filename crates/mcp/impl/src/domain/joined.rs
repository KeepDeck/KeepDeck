//! How the tools of several servers stand in one list, for a CLI that can be
//! told of only one server.

/// Between a server's name and its tool's. The library gives no server a name
/// with a dot, so the first one is the seam, whatever the tool is called: `a`
/// with `b_c` and `a_b` with `c` are two names here. A CLI that allows no dot
/// in a tool's name may still make one of them, and offer only the first.
const SEAM: char = '.';

/// What `tool` of `server` is called in the one list.
pub(crate) fn name(server: &str, tool: &str) -> String {
    format!("{server}{SEAM}{tool}")
}

/// The server and the tool a name from the list stands for.
pub(crate) fn parts(name: &str) -> Option<(&str, &str)> {
    name.split_once(SEAM)
}
