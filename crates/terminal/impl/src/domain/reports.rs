//! What a terminal hands out of what its program reports about itself, and
//! what of it goes on the clipboard.
//!
//! Every report goes out as read, in order — but a title and the clipboard.
//! A program may name its terminal on every line it prints, and whoever
//! shows a title needs only the one the terminal has now: of the titles one
//! piece of output sets, only the last goes out, and that one only when it
//! differs from the title handed out last. So the titles a terminal hands
//! out are as rare as the pieces its program's output is read in, at most,
//! and fewer as long as the name stays. A request to write the clipboard
//! (OSC 52) goes on the clipboard as [`osc52`] says, in its place among the
//! others, and not out.

#[cfg(test)]
mod tests;

use keepdeck_vt::Fact;

use super::clipboard::osc52;

/// What becomes of a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// It goes out.
    Out(Fact),
    /// This text goes on the clipboard.
    Clipboard(String),
}

/// What becomes of `facts`, the reports one piece of output was read with,
/// in their order; `told` is the title handed out last, and becomes the one
/// handed out now, if any.
pub fn told(told: &mut Option<String>, facts: Vec<Fact>) -> Vec<Report> {
    let last = facts
        .iter()
        .rposition(|fact| matches!(fact, Fact::Title(_)));
    facts
        .into_iter()
        .enumerate()
        .filter_map(|(at, fact)| match fact {
            Fact::Title(title) if Some(at) == last && told.as_ref() != Some(&title) => {
                *told = Some(title.clone());
                Some(Report::Out(Fact::Title(title)))
            }
            Fact::Title(_) => None,
            Fact::Clipboard(request) => osc52(request).map(Report::Clipboard),
            Fact::Cwd(_) | Fact::Prompt { .. } | Fact::IconName(_) | Fact::ProgramStatus(_) => {
                Some(Report::Out(fact))
            }
        })
        .collect()
}
