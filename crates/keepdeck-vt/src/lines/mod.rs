//! Lines of output and their numbers.

/// A line of output's number: the lines evicted before it count, so it is
/// never reused while the main screen only scrolls. A view carries the number
/// of the first line it holds as [`RenderView::first`](crate::RenderView::first).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineNo(pub u64);
