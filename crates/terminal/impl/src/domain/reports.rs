//! What a terminal hands out of what its program reports about itself.
//!
//! Every report goes out as read, in order — but a title. A program may name
//! its terminal on every line it prints, and whoever shows a title needs
//! only the one the terminal has now: of the titles one piece of output
//! sets, only the last goes out, and that one only when it differs from the
//! title handed out last. So the titles a terminal hands out are as rare as
//! the pieces its program's output is read in, at most, and fewer as long as
//! the name stays.

#[cfg(test)]
mod tests;

use keepdeck_vt::Fact;

/// What goes out of `facts`, the reports one piece of output was read with,
/// in their order; `told` is the title handed out last, and becomes the one
/// handed out now, if any.
pub fn told(told: &mut Option<String>, facts: Vec<Fact>) -> Vec<Fact> {
    let last = facts
        .iter()
        .rposition(|fact| matches!(fact, Fact::Title(_)));
    facts
        .into_iter()
        .enumerate()
        .filter_map(|(at, fact)| match fact {
            Fact::Title(title) if Some(at) == last && told.as_ref() != Some(&title) => {
                *told = Some(title.clone());
                Some(Fact::Title(title))
            }
            Fact::Title(_) => None,
            Fact::Cwd(_) | Fact::Prompt { .. } | Fact::IconName(_) | Fact::Clipboard(_) => {
                Some(fact)
            }
        })
        .collect()
}
