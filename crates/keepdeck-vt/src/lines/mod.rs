//! Lines of output and their numbers.

/// A line of output's number: the lines evicted before it count, so it is
/// never reused while the main screen only scrolls. The first line
/// [`RenderView::rows`](crate::RenderView::rows) holds is
/// `LineNo(lines_evicted())`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineNo(pub u64);
