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
/// on, and, where the claim counts, how long the answers behind it took, in
/// milliseconds.
///
/// The limits come with an answer's first bytes and its counters move at its
/// end, so what the claim says is as old as the answer was long. Of several
/// answers since the last claim the time is the sum: no less than any took.
///
/// - First seen, or of another session: they prove nothing yet.
/// - The same as before: the claim is an echo.
/// - One higher and none lower: an answer came in, and the claim counts.
/// - One lower: they began anew, or a report came late. Compared with the
///   highest ever seen, the pane would be silent until it passed that.
/// - None sent: nothing is known, and nothing changes.
pub fn witnessed(last: Option<&Counters>, sent: Option<Counters>) -> (Option<Counters>, Option<i64>) {
    let Some(sent) = sent else { return (last.cloned(), None) };
    let took = last
        .filter(|last| {
            last.session == sent.session
                && sent.cost_usd >= last.cost_usd
                && sent.api_ms >= last.api_ms
                && **last != sent
        })
        .map(|last| (sent.api_ms - last.api_ms).ceil() as i64);
    (Some(sent), took)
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
        for (why, sent, took) in [
            ("an echo", at("s", 1.0, 100.0), None),
            ("cost rose", at("s", 1.1, 100.0), Some(0)),
            ("time rose", at("s", 1.0, 100.5), Some(1)),
            ("both rose", at("s", 1.1, 3_100.0), Some(3_000)),
            ("cost fell", at("s", 0.9, 101.0), None),
            ("time fell", at("s", 1.1, 99.0), None),
            ("another session", at("t", 2.0, 200.0), None),
        ] {
            assert_eq!(witnessed(last.as_ref(), sent.clone()), (sent, took), "{why}");
        }
        assert_eq!(witnessed(None, last.clone()), (last.clone(), None), "first seen");
        assert_eq!(witnessed(last.as_ref(), None), (last, None), "none sent");
    }
}
