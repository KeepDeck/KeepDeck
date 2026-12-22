use super::*;
use crate::domain::activity::days;
use keepdeck_calendar::{Day, Zone};
use std::fs;
use std::time::Duration;

const FILE: &str = r#"{"version":1,"days":[{"day":"2026-12-21","first":1797843600000,"last":1797872400000},{"day":"2026-12-22","first":1797930000000,"last":1797930000000}]}"#;

fn held() -> Days {
    let day = |day, first, last| (Day::new(2026, 12, day).unwrap(), Reports { first, last });
    Days::from([day(21, 1_797_843_600_000, 1_797_872_400_000), day(22, 1_797_930_000_000, 1_797_930_000_000)])
}

#[test]
fn a_file_is_written_as_it_is_read() {
    assert_eq!(String::from_utf8(encode(&held()).unwrap()).unwrap(), FILE);
    assert_eq!(decode(FILE.as_bytes()), Some(Filed::Days(held())));
    assert_eq!(decode(br#"{"version":1,"days":[]}"#), Some(Filed::Days(Days::new())));
    assert_eq!(decode(br#"{"version":2,"weeks":{}}"#), Some(Filed::Newer));
}

#[test]
fn what_is_no_such_file_is_not_understood() {
    let others: [&[u8]; 7] = [
        b"",
        b"[]",
        br#"{"days":[]}"#,
        br#"{"version":0,"days":[]}"#,
        br#"{"version":1}"#,
        br#"{"version":1,"days":[{"day":"22.12.2026","first":1,"last":1}]}"#,
        b"{\"version\":1,\"days\":[],\"a\":\"\xff\"}",
    ];
    for bytes in others {
        assert_eq!(decode(bytes), None, "{}", String::from_utf8_lossy(bytes));
    }
}

#[tokio::test(start_paused = true)]
async fn a_day_reported_is_there_after_a_restart() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join(ACTIVITY_FILE);
    fs::write(&file, FILE).unwrap();
    let utc = Zone::named("UTC").unwrap();
    let day = Day::new(2026, 12, 23).unwrap();
    let noon = day.begins(&utc).unwrap() + 43_200_000;
    let mut all = held();
    all.insert(day, Reports { first: noon, last: noon });
    let first = start(home.path());
    first.send(Event::Reported(days(&[noon as f64], noon, &utc)));
    let written = async {
        while fs::read(&file).unwrap() != encode(&all).unwrap() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), written).await.unwrap();
    drop(first);
    let again = start(home.path());
    let mut states = again.state();
    let read = states.wait_for(|at| at.value.days().is_some());
    let days = tokio::time::timeout(Duration::from_secs(60), read).await.unwrap().unwrap().value.days().cloned();
    assert_eq!(days, Some(all));
}
