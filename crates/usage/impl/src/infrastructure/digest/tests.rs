use super::*;
use crate::domain::digest::Digest;
use crate::domain::ledger::disk::{call, Disk};
use crate::domain::files::Trouble;
use crate::infrastructure::wire::StatusForm;
use std::fs;
use std::sync::Mutex;
use std::time::Duration;
use tempfile::TempDir;

fn filed(year: i16, month: i8, day: i8) -> Filed {
    Filed { week: Day::new(year, month, day).unwrap(), beside: Map::new() }
}

#[test]
fn a_week_is_written_as_release_0_38_9_reads_it_and_reads_back_the_same() {
    let monday = filed(2026, 12, 14);
    assert_eq!(String::from_utf8(encode(&monday).unwrap()).unwrap(), r#"{"version":2,"week":20801}"#);
    let newer = Filed { beside: Map::from_iter([("a".to_string(), Value::Null)]), ..monday.clone() };
    for of in [monday, newer, filed(1969, 12, 29)] {
        assert_eq!(decode(&encode(&of).unwrap()), Some(of));
    }
}

#[test]
fn what_is_no_such_file_is_not_understood() {
    let others: [&[u8]; 10] = [
        b"",
        b"null",
        b"{}",
        br#"{"week":20801}"#,
        br#"{"version":1,"week":1797206400000}"#,
        br#"{"version":3,"week":20801}"#,
        br#"{"version":2}"#,
        br#"{"version":2,"week":20801.5}"#,
        br#"{"version":2,"week":1e300}"#,
        b"{\"version\":2,\"week\":\"\xff\"}",
    ];
    for bytes in others {
        assert_eq!(decode(bytes), None, "{}", String::from_utf8_lossy(bytes));
    }
}

/// It remembers what it was asked to tell.
#[derive(Default)]
struct Notices(Mutex<Vec<(u64, Digest)>>);

impl DigestNotices for Notices {
    fn week_over(&self, attempt: u64, digest: &Digest) -> bool {
        self.0.lock().unwrap().push((attempt, digest.clone()));
        true
    }
}

impl Notices {
    async fn first(&self) -> (u64, Digest) {
        until(|| self.0.lock().unwrap().first().cloned()).await
    }
}

async fn until<T>(holds: impl Fn() -> Option<T>) -> T {
    let waited = async {
        loop {
            if let Some(found) = holds() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(600), waited).await.expect("it never comes to that")
}

/// The Monday of last week, by the clock of this computer.
fn last_monday() -> Day {
    moment(now() as i64, &Zone::reader()).unwrap().monday.plus(-7).unwrap()
}

/// A ledger with one call in the middle of last week.
fn told() -> Arc<Told> {
    let at = last_monday().plus(3).unwrap().begins(&Zone::reader()).unwrap() as f64;
    let mut disk = Disk::default();
    disk.book("s", at - 1.0, vec![call("a", at, 5.0)]);
    let told = Arc::new(Told::default());
    told.tell(StatusForm::default(), Some(disk.contents()), Some(1));
    told
}

fn text(home: &TempDir, name: &str) -> Option<String> {
    fs::read_to_string(home.path().join(name)).ok()
}

#[tokio::test(start_paused = true)]
async fn the_week_is_told_with_the_figures_of_the_ledger_and_written_once_it_was_shown() {
    let home = tempfile::tempdir().unwrap();
    let before = encode(&Filed { week: last_monday().plus(-7).unwrap(), beside: Map::new() }).unwrap();
    fs::write(home.path().join(DIGEST_FILE), &before).unwrap();
    let after = String::from_utf8(encode(&Filed { week: last_monday(), beside: Map::new() }).unwrap()).unwrap();
    let notices = Arc::new(Notices::default());
    let machine = start(home.path(), told(), notices.clone());
    machine.send(Event::PageListens);
    let (attempt, digest) = notices.first().await;
    assert_eq!((digest.week, digest.totals.used, digest.incomplete), (last_monday(), true, false));
    machine.send(Event::Answered { attempt, shown: true });
    until(|| text(&home, DIGEST_FILE).filter(|now| *now == after)).await;
    assert_eq!(text(&home, "digest.json.v2.bak").map(String::into_bytes), Some(before));
}

#[tokio::test(start_paused = true)]
async fn a_damaged_file_is_put_aside_and_the_reader_can_know() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join(DIGEST_FILE), "{\"version\":2,\"we").unwrap();
    let machine = start(home.path(), Arc::new(Told::default()), Arc::new(Notices::default()));
    let kept_as = "digest.json.unreadable.bak".to_string();
    until(|| (machine.state().borrow().value.trouble() == Some(Trouble::Damaged { kept_as: kept_as.clone() })).then_some(())).await;
    assert_eq!(text(&home, &kept_as).as_deref(), Some("{\"version\":2,\"we"));
}
