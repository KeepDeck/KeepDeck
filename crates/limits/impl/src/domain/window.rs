//! Where a limit window lies on the calendar.

/// A window's period, as far as its provider says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Period {
    /// Its nominal length; none for a plan's limit, which names none.
    pub length_ms: Option<i64>,
    /// Where it began, stated by a provider whose period is no fixed length
    /// back from its reset: a calendar month.
    pub starts_at: Option<i64>,
    pub resets_at: Option<i64>,
}

/// From a period's start to its reset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub from: i64,
    pub to: i64,
}

impl Period {
    /// From the stated start, else its length back from the reset. None for
    /// a period of no time, or one that says too little.
    ///
    /// The plugin contract's `windowBounds` answers the same; both are held
    /// to one file of cases.
    pub fn bounds(&self) -> Option<Bounds> {
        let to = self.resets_at?;
        let from = match self.starts_at {
            Some(from) => from,
            None => to - self.length_ms?,
        };
        (from < to).then_some(Bounds { from, to })
    }

    /// How long it lasts: a calendar month's own 28 to 31 days, not its
    /// nominal 30.
    pub fn lasts_ms(&self) -> Option<i64> {
        self.bounds().map(|bounds| bounds.to - bounds.from).or(self.length_ms)
    }

    /// Its reset has passed: a reading of it says nothing of the window
    /// after it.
    pub fn over(&self, now: i64) -> bool {
        self.resets_at.is_some_and(|reset| now >= reset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases the plugin contract's own test reads too.
    const CASES: &str = include_str!("../../../../../packages/plugin-api/src/context/windowBounds.cases.json");

    #[test]
    fn a_window_lies_where_the_plugin_contract_puts_it() {
        let cases: serde_json::Value = serde_json::from_str(CASES).unwrap();
        let cases = cases.as_array().unwrap();
        assert!(cases.len() >= 8);
        for case in cases {
            let window = &case["window"];
            let period = Period {
                length_ms: window["windowMinutes"].as_i64().map(|minutes| minutes * 60_000),
                starts_at: window["startsAt"].as_i64(),
                resets_at: window["resetsAt"].as_i64(),
            };
            let bounds = case["bounds"]["from"].as_i64().map(|from| Bounds { from, to: case["bounds"]["to"].as_i64().unwrap() });
            assert_eq!(period.bounds(), bounds, "{}", case["name"]);
        }
    }
}
