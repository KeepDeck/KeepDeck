//! The calls from before a limit's window, read beside the ledger: on a
//! connection of its own, so that no booking waits for a reader of figures.

use std::path::Path;
use std::time::Duration;

use keepdeck_sqlite::Result;
use rusqlite::{params, Connection, OpenFlags};

use super::{id_of, number, tokens, CALL, REVISION};
use crate::domain::booking::Kept;
use crate::domain::figures::window::Cut;
use crate::domain::model::TokenCounts;
use crate::infrastructure::LOG;

/// A reader waits for a writer only while the store is put right after a
/// crash, or put back. The figures do without the calls then.
const BUSY: Duration = Duration::from_millis(100);

/// What was read, all of one moment.
#[derive(Debug, PartialEq)]
pub struct Earlier {
    pub revision: i64,
    /// For each cut, in their order, the tokens of its calls that can be read.
    pub calls: Vec<Vec<TokenCounts>>,
}

/// The calls of each of `cuts` from its quarter hour on and before its
/// window, from the store at `path`; none when they cannot be had.
pub fn read(path: &Path, cuts: &[Cut]) -> Option<Earlier> {
    let read = read_all(path, cuts);
    read.inspect_err(|error| log::warn!(target: LOG, "the calls from before a window cannot be read: {error:?}")).ok()
}

fn read_all(path: &Path, cuts: &[Cut]) -> Result<Earlier> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(BUSY)?;
    let tx = conn.unchecked_transaction()?;
    let revision = number(&tx, REVISION)?.unwrap_or(0);
    let mut calls = Vec::with_capacity(cuts.len());
    for cut in cuts {
        let earlier = format!("SELECT {CALL} FROM call_model m CROSS JOIN call c ON c.model = m.id WHERE m.name = ?2 AND c.session = ?1 AND c.at >= ?3 AND c.at < ?4");
        let mut earlier = tx.prepare_cached(&earlier)?;
        let mut rows = earlier.query(params![id_of(&tx, &cut.session)?, cut.model, cut.quarter as f64, cut.before() as f64])?;
        let mut of_it = Vec::new();
        while let Some(row) = rows.next()? {
            if let Kept::Whole(tokens) = tokens(row) {
                of_it.push(tokens);
            }
        }
        calls.push(of_it);
    }
    Ok(Earlier { revision, calls })
}

#[cfg(test)]
mod tests {
    use super::super::super::fixtures::*;
    use super::*;
    use crate::domain::figures::ask::{Question, Window};
    use crate::domain::figures::state::Figures;
    use crate::domain::figures::window::cuts;
    use crate::domain::snapshot::Snapshot;
    use rusqlite::TransactionBehavior;

    const MINUTE: f64 = 60_000.0;

    /// The cuts of a window from then on, by what the store holds.
    fn cuts_from(path: &Path, from: f64) -> Vec<Cut> {
        let (_, contents) = super::super::Store::open(path, 9).unwrap().load().unwrap();
        let window = Window { agent: "claude".into(), from: from as i64, to: (from + 300.0 * MINUTE) as i64 };
        cuts(&Figures::of(&Snapshot::of(contents, AT)), &[Question::Window(window)], (AT + 60.0 * MINUTE) as i64)
    }

    fn outputs(earlier: &Earlier) -> Vec<Vec<f64>> {
        earlier.calls.iter().map(|calls| calls.iter().filter_map(|call| call.output).collect()).collect()
    }

    #[test]
    fn the_calls_of_a_cut_are_those_from_its_quarter_hour_on_and_before_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        let mut store = seen(&path);
        // The quarter hour begins 100 s before AT.
        let calls = vec![call("older", AT - 2.0 * MINUTE, 1.0), call("a", AT, 2.0), call("b", AT + MINUTE, 4.0), call("c", AT + 2.0 * MINUTE, 8.0)];
        book(&mut store, calls);
        let revision = store.load().unwrap().0.revision;
        let cuts = cuts_from(&path, AT + MINUTE);
        let earlier = read(&path, &cuts).unwrap();
        assert_eq!((earlier.revision, outputs(&earlier)), (revision, vec![vec![2.0]]), "one at its start is inside");

        store.conn.execute("UPDATE call SET model = NULL WHERE at = ?1", [AT]).unwrap();
        assert_eq!(outputs(&read(&path, &cuts).unwrap()), [Vec::<f64>::new()], "of no model");
        let cuts = cuts_from(&path, AT + 2.0 * MINUTE);
        store.conn.execute("UPDATE call SET unread = '?' WHERE at = ?1", [AT + MINUTE]).unwrap();
        assert_eq!(outputs(&read(&path, &cuts).unwrap()), [Vec::<f64>::new()], "one that cannot be read is left out");
    }

    #[test]
    fn it_waits_for_no_booking_and_says_when_there_is_nothing_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        let mut store = seen(&path);
        book(&mut store, vec![call("a", AT, 2.0), call("b", AT + 2.0 * MINUTE, 4.0)]);
        let cuts = cuts_from(&path, AT + MINUTE);
        let booking = store.conn.transaction_with_behavior(TransactionBehavior::Immediate).unwrap();
        booking.execute("UPDATE call SET at = at + 1", []).unwrap();
        assert_eq!(outputs(&read(&path, &cuts).unwrap()), [vec![2.0]]);
        booking.rollback().unwrap();
        assert_eq!(read(&dir.path().join("none.sqlite"), &cuts), None);
        assert!(!dir.path().join("none.sqlite").exists());
    }
}
