//! Whether a pane's word on the limits is news. Claude sends its limits on a
//! timer, the same frozen ones over and over; they come with an answer of its
//! API alone, so they count only when the pane's counters of its API moved.

/// The counters a pane's claim comes with, both only ever growing within one
/// run of its process.
#[derive(Clone, Debug, PartialEq)]
pub struct Counters {
    pub session: String,
    pub cost_usd: f64,
    pub api_ms: f64,
}

/// One claim against the `last` counters of its pane: what they are from now
/// on, and whether the claim counts.
///
/// - First seen, or of another session: they prove nothing yet.
/// - The same as before: the claim is an echo.
/// - One higher and none lower: an answer came in, and the claim counts.
/// - One lower: they began anew, or a report came late. Compared with the
///   highest ever seen, the pane would be silent until it passed that.
/// - None sent: nothing is known, and nothing changes.
pub fn witnessed(last: Option<&Counters>, sent: Option<Counters>) -> (Option<Counters>, bool) {
    let Some(sent) = sent else { return (last.cloned(), false) };
    let counts = last.is_some_and(|last| {
        last.session == sent.session
            && sent.cost_usd >= last.cost_usd
            && sent.api_ms >= last.api_ms
            && *last != sent
    });
    (Some(sent), counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(session: &str, cost_usd: f64, api_ms: f64) -> Option<Counters> {
        Some(Counters { session: session.into(), cost_usd, api_ms })
    }

    #[test]
    fn a_claim_counts_only_behind_an_answer_of_the_api() {
        let last = at("s", 1.0, 100.0);
        for (why, sent, counts) in [
            ("an echo", at("s", 1.0, 100.0), false),
            ("cost rose", at("s", 1.1, 100.0), true),
            ("time rose", at("s", 1.0, 101.0), true),
            ("both rose", at("s", 1.1, 101.0), true),
            ("cost fell", at("s", 0.9, 101.0), false),
            ("time fell", at("s", 1.1, 99.0), false),
            ("another session", at("t", 2.0, 200.0), false),
        ] {
            assert_eq!(witnessed(last.as_ref(), sent.clone()), (sent, counts), "{why}");
        }
        assert_eq!(witnessed(None, last.clone()), (last.clone(), false), "first seen");
        assert_eq!(witnessed(last.as_ref(), None), (last, false), "none sent");
    }

    #[test]
    fn counters_that_began_anew_count_from_there() {
        let (last, _) = witnessed(at("s", 5.0, 500.0).as_ref(), at("s", 0.1, 10.0));
        assert!(witnessed(last.as_ref(), at("s", 0.2, 20.0)).1);
    }
}
