use super::*;
use crate::domain::files::Trouble;
use crate::domain::awards::catalogue::Metric;
use crate::domain::figures::ask::{Found, Question};
use crate::domain::ledger::disk::{call, Disk, DAY, MADE, MINUTE};
use crate::domain::ledger::Contents;
use crate::infrastructure::wire::{StatusForm, TroubleForm};
use std::sync::Mutex;
use tempfile::TempDir;

const COPY: &str = "achievements.json.last.bak";

fn ids(of: &[&str]) -> BTreeSet<String> {
    of.iter().map(|id| id.to_string()).collect()
}

fn filed(version: u64, notified: &[&str], kept: &[&str]) -> Filed {
    Filed { version, notified: ids(notified), kept: ids(kept), beside: Map::new() }
}

fn names(home: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(home).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn text(home: &TempDir, name: &str) -> String {
    fs::read_to_string(home.path().join(name)).unwrap()
}

/// It remembers what it was asked to tell.
#[derive(Default)]
struct Notices(Mutex<Vec<(u64, Vec<String>)>>);

impl AwardNotices for Notices {
    fn won(&self, attempt: u64, ids: &[String]) -> bool {
        self.0.lock().unwrap().push((attempt, ids.to_vec()));
        true
    }
}

struct App {
    machine: Runtime<State, Event>,
    notices: Arc<Notices>,
}

impl App {
    fn on(home: &TempDir) -> App {
        App::with(home, &Arc::default())
    }

    fn with(home: &TempDir, told: &Arc<Told>) -> App {
        let notices = Arc::new(Notices::default());
        App { machine: start(home.path(), told, notices.clone()), notices }
    }

    fn measure(&self, earned: &[&str]) {
        self.machine.send(Event::Measured(Earning { earned: ids(earned), ..Earning::default() }));
    }

    async fn until_won(&self, id: &str) {
        self.until(|state| state.won().is_some_and(|won| won.contains(id))).await;
    }

    async fn until(&self, holds: impl Fn(&State) -> bool) {
        let mut states = self.machine.state();
        tokio::time::timeout(Duration::from_secs(3_600), states.wait_for(|at| holds(&at.value))).await.expect("it never comes to that").unwrap();
    }
}

/// Until `name` in `home` says this.
async fn says(home: &TempDir, name: &str, expected: &str) {
    let written = async {
        while fs::read_to_string(home.path().join(name)).ok().as_deref() != Some(expected) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3_600), written).await.unwrap_or_else(|_| panic!("{name} says {:?}", fs::read_to_string(home.path().join(name))));
}

#[test]
fn a_file_is_written_as_release_0_38_9_reads_it_and_reads_back_the_same() {
    let written = filed(4, &["tokens-1000000", "sessions-1"], &["tokens-1000000", "sessions-1", "spendUsd-10"]);
    let bytes = encode(&written).unwrap();
    assert_eq!(String::from_utf8(bytes.clone()).unwrap(), r#"{"version":4,"notified":["sessions-1","tokens-1000000"],"kept":["sessions-1","spendUsd-10","tokens-1000000"]}"#);
    assert_eq!(decode(&bytes), Some(written));
    let newer = Filed { beside: Map::from_iter([("a".to_string(), Value::from(vec![1])), ("z".to_string(), Value::Null)]), ..filed(5, &[], &[]) };
    assert_eq!(decode(&encode(&newer).unwrap()), Some(newer));
}

#[test]
fn files_of_older_builds_are_understood() {
    // As 0.31.0 wrote it.
    assert_eq!(decode(br#"{"version":2,"notified":["sessions-1"]}"#), Some(filed(2, &["sessions-1"], &[])));
    for version in ["", r#""version":null,"#, r#""version":"3","#, r#""version":0,"#, r#""version":2.5,"#, r#""version":-1,"#] {
        assert_eq!(decode(format!(r#"{{{version}"notified":["a",7,null,"b"],"kept":"c"}}"#).as_bytes()), Some(filed(1, &["a", "b"], &[])), "{version}");
    }
    assert_eq!(decode(br#"{"version":3.0,"notified":[]}"#).map(|filed| filed.version), Some(3));
}

#[test]
fn what_is_no_such_file_is_not_understood() {
    let others: [&[u8]; 8] = [b"", b"null", b"[]", b"{}", br#"{"version":4,"notified":{}}"#, br#"{"version":4,"kept":["a"]}"#, br#"{"version":4,"notified":["a"#, b"{\"version\":4,\"notified\":[\"\xff\"]}"];
    for bytes in others {
        assert_eq!(decode(bytes), None, "{}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn a_file_is_missing_damaged_or_refused_and_never_one_for_the_other() {
    let home = tempfile::tempdir().unwrap();
    let files = AwardsFiles::in_home(home.path());
    assert_eq!((files.read(Which::File), files.read(Which::Copy)), (Read::Missing, Read::Missing));
    fs::write(home.path().join(AWARDS_FILE), "").unwrap();
    fs::create_dir(home.path().join(COPY)).unwrap();
    assert_eq!((files.read(Which::File), files.read(Which::Copy)), (Read::NotUnderstood, Read::Refused));
    assert_eq!(AwardsFiles::in_home(&home.path().join("nowhere")).older().unwrap(), Older::default());
}

#[test]
fn older_copies_are_those_from_before_an_update_and_any_other_only_shows_that_there_was_a_file() {
    let home = tempfile::tempdir().unwrap();
    let files = AwardsFiles::in_home(home.path());
    let put = |name: &str, text: &str| fs::write(home.path().join(name), text).unwrap();
    put(COPY, r#"{"version":4,"notified":["last"]}"#);
    put("achievements.json.bak.1797940800000", "{}");
    put("deck.json.v3.bak", r#"{"version":3,"notified":["deck"]}"#);
    assert_eq!(files.older().unwrap(), Older::default());
    put("achievements.json.unreadable.bak", r#"{"version":3,"notified":["unreadable"]}"#);
    assert_eq!(files.older().unwrap(), Older { any: true, understood: vec![] });
    put("achievements.json.v2.bak", r#"{"version":2,"notified":["two"]}"#);
    put("achievements.json.v3.bak", "damaged");
    put("achievements.json.v3.2.bak", r#"{"version":3,"notified":["three"]}"#);
    put("achievements.json.vx.bak", r#"{"version":3,"notified":["x"]}"#);
    assert_eq!(files.older().unwrap().understood, [filed(2, &["two"], &[]), filed(3, &["three"], &[])]);
    fs::create_dir(home.path().join("achievements.json.v1.bak")).unwrap();
    assert!(files.older().is_err(), "it may hold what no other does");
}

#[test]
fn what_is_damaged_is_kept_each_under_a_name_of_its_own() {
    let home = tempfile::tempdir().unwrap();
    let files = AwardsFiles::in_home(home.path());
    let damaged = |name: &str, which, text: &str| {
        fs::write(home.path().join(name), text).unwrap();
        keep_damaged(files.path(which)).unwrap()
    };
    assert_eq!(damaged(AWARDS_FILE, Which::File, "one"), "achievements.json.unreadable.bak");
    assert_eq!(damaged(AWARDS_FILE, Which::File, "two"), "achievements.json.unreadable.2.bak");
    assert_eq!(damaged(COPY, Which::Copy, "three"), "achievements.json.last.bak.unreadable.bak");
    assert_eq!((text(&home, "achievements.json.unreadable.bak"), text(&home, "achievements.json.unreadable.2.bak")), ("one".into(), "two".into()));
}

#[tokio::test(start_paused = true)]
async fn an_update_keeps_the_file_as_it_was_and_ten_starts_keep_it_once() {
    let home = tempfile::tempdir().unwrap();
    let before = r#"{"version":3,"notified":["sessions-1"],"kept":["sessions-1","tokens-1000000"]}"#;
    fs::write(home.path().join(AWARDS_FILE), before).unwrap();
    for start in 0..10 {
        let app = App::on(&home);
        app.machine.send(Event::PageListens);
        app.measure(&["sessions-1", "tokens-1000000", "sessionHours-8"]);
        app.until(|state| state.won().is_some_and(|won| won.contains("sessionHours-8"))).await;
        if start == 0 {
            says(&home, AWARDS_FILE, r#"{"version":5,"notified":["sessionHours-8","sessions-1"],"kept":["sessionHours-8","sessions-1","tokens-1000000"]}"#).await;
            let asked = app.notices.0.lock().unwrap().clone();
            assert_eq!(asked.first().map(|(_, ids)| ids.clone()), Some(vec!["tokens-1000000".to_string()]));
            app.machine.send(Event::Answered { attempt: asked[0].0, shown: ids(&["tokens-1000000"]) });
        }
        says(&home, AWARDS_FILE, r#"{"version":5,"notified":["sessionHours-8","sessions-1","tokens-1000000"],"kept":["sessionHours-8","sessions-1","tokens-1000000"]}"#).await;
        assert_eq!(app.notices.0.lock().unwrap().len(), usize::from(start == 0));
    }
    assert_eq!(names(&home), [AWARDS_FILE, COPY, "achievements.json.v3.bak"]);
    assert_eq!(text(&home, "achievements.json.v3.bak"), before);
    assert_eq!(text(&home, COPY), text(&home, AWARDS_FILE));
}

/// The file of version 4 names the ladder of projects after workspaces.
#[tokio::test(start_paused = true)]
async fn the_awards_of_workspaces_are_neither_lost_nor_told_twice_over_two_starts() {
    let home = tempfile::tempdir().unwrap();
    let before = r#"{"version":4,"notified":["of-a-newer-build","sessions-1","workspaces-2"],"kept":["of-a-newer-build","sessions-1","workspaces-10","workspaces-2","workspaces-5"],"beside":{"a":[1]}}"#;
    let after = r#"{"version":5,"notified":["of-a-newer-build","projects-10","projects-2","projects-5","sessions-1","tokens-1000000"],"kept":["of-a-newer-build","projects-10","projects-2","projects-5","sessions-1","tokens-1000000"],"beside":{"a":[1]}}"#;
    fs::write(home.path().join(AWARDS_FILE), before).unwrap();
    for start in 0..2 {
        let app = App::on(&home);
        app.measure(&["sessions-1", "projects-2", "tokens-1000000"]);
        // Known before anybody listens, so that one ask has all that is owed.
        app.until_won("tokens-1000000").await;
        app.machine.send(Event::PageListens);
        if start == 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let (attempt, owed) = app.notices.0.lock().unwrap()[0].clone();
            assert_eq!(ids(&owed.iter().map(String::as_str).collect::<Vec<_>>()), ids(&["projects-10", "projects-5", "tokens-1000000"]), "what was never told, and what was just won");
            app.machine.send(Event::Answered { attempt, shown: owed.into_iter().collect() });
        }
        says(&home, AWARDS_FILE, after).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(app.notices.0.lock().unwrap().len(), usize::from(start == 0));
    }
    assert_eq!(text(&home, "achievements.json.v4.bak"), before);
    assert_eq!(text(&home, COPY), text(&home, AWARDS_FILE));
}

/// The machine asks, the disk does.
#[tokio::test(start_paused = true)]
async fn a_damaged_file_is_read_again_from_its_copy() {
    let home = tempfile::tempdir().unwrap();
    let held = r#"{"version":5,"notified":["models-3"],"kept":["models-3"]}"#;
    fs::write(home.path().join(AWARDS_FILE), "{\"version\":4,\"noti").unwrap();
    fs::write(home.path().join(COPY), held).unwrap();
    let app = App::on(&home);
    app.machine.send(Event::PageListens);
    app.measure(&[]);
    says(&home, AWARDS_FILE, held).await;
    app.until(|state| state.trouble() == Some(Trouble::Damaged { kept_as: "achievements.json.unreadable.bak".into() })).await;
    assert_eq!(text(&home, "achievements.json.unreadable.bak"), "{\"version\":4,\"noti");
    assert_eq!(*app.notices.0.lock().unwrap(), []);
}

#[tokio::test(start_paused = true)]
async fn a_file_that_cannot_be_read_is_read_once_it_can() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join(AWARDS_FILE)).unwrap();
    let app = App::on(&home);
    app.measure(&["sessions-1"]);
    app.until(|state| state.trouble() == Some(Trouble::Unreadable)).await;
    assert_eq!(names(&home), [AWARDS_FILE]);
    fs::remove_dir(home.path().join(AWARDS_FILE)).unwrap();
    fs::write(home.path().join(AWARDS_FILE), r#"{"version":4,"notified":[],"kept":[]}"#).unwrap();
    says(&home, AWARDS_FILE, r#"{"version":5,"notified":[],"kept":["sessions-1"]}"#).await;
}

/// Where nobody is there to tell the user, nothing counts as told.
#[tokio::test(start_paused = true)]
async fn without_a_page_an_award_stays_owed() {
    struct Nobody;
    impl AwardNotices for Nobody {
        fn won(&self, _: u64, _: &[String]) -> bool {
            false
        }
    }
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join(AWARDS_FILE), r#"{"version":4,"notified":[],"kept":[]}"#).unwrap();
    let machine = start(home.path(), &Arc::default(), Arc::new(Nobody));
    machine.send(Event::PageListens);
    machine.send(Event::Measured(Earning { earned: ids(&["sessions-1"]), ..Earning::default() }));
    says(&home, AWARDS_FILE, r#"{"version":5,"notified":[],"kept":["sessions-1"]}"#).await;
}

/// A ledger in which each of these sessions made one call, of a million
/// tokens.
fn booked(sessions: &[&str]) -> Contents {
    let mut disk = Disk::default();
    for session in sessions {
        disk.book(session, MADE, vec![call(session, MADE + MINUTE, 1e6)]);
    }
    disk.contents()
}

#[tokio::test(start_paused = true)]
async fn a_ledger_that_could_not_be_loaded_is_not_measured_and_one_without_usage_is() {
    let home = tempfile::tempdir().unwrap();
    let told = Arc::new(Told::default());
    let app = App::with(&home, &told);
    told.tell(StatusForm { loading: true, trouble: Some(TroubleForm::Refused), ..StatusForm::default() }, None, None);
    tokio::time::sleep(Duration::from_secs(60)).await;
    let won = app.machine.state().borrow().value.won().cloned();
    assert_eq!((names(&home).len(), won), (0, Some(BTreeSet::new())), "or what is there later would be new, and not that of a new user");
    told.tell(StatusForm::default(), Some(booked(&[])), Some(1));
    says(&home, AWARDS_FILE, r#"{"version":5,"notified":[],"kept":[]}"#).await;
}

#[tokio::test(start_paused = true)]
async fn the_ledger_is_measured_as_it_changes_and_no_sooner_than_five_seconds_after_the_last_time() {
    let home = tempfile::tempdir().unwrap();
    let told = Arc::new(Told::default());
    let app = App::with(&home, &told);
    told.tell(StatusForm::default(), Some(booked(&["a"])), Some(1));
    app.until_won("sessions-1").await;
    let measured = tokio::time::Instant::now();
    told.tell_won(app.machine.state().borrow().value.won().cloned());
    let sessions = || {
        let reply = told.ask(&[Question::Awards], (MADE + DAY) as i64, &Zone::named("UTC").unwrap(), |_| None).unwrap();
        let Found::Awards { awards } = &reply.answers[0].found else { panic!("{reply:?}") };
        (reply.rev, awards.as_ref().and_then(|awards| awards.ladders.iter().find(|ladder| ladder.metric == Metric::Sessions)).map(|ladder| ladder.value))
    };
    told.tell(StatusForm::default(), Some(booked(&["a", "b", "c", "d"])), Some(2));
    told.tell(StatusForm::default(), Some(booked(&["a", "b", "c", "d", "e"])), Some(3));
    assert_eq!(sessions().1, Some(1.0), "whoever asks has the last measuring, and not the newest ledger");
    app.until_won("sessions-5").await;
    let after = measured.elapsed();
    assert!(after > REST - Duration::from_millis(500) && after < REST * 2, "the newest, and none in between: {after:?}");
    tokio::time::sleep(Duration::from_secs(60)).await;
    let last = sessions();
    assert_eq!(last.1, Some(5.0));
    for _ in 0..10 {
        assert_eq!(sessions(), last, "and asking measures nothing");
    }
}

/// After an update a day award is quiet while usage is late, and only then.
#[tokio::test(start_paused = true)]
async fn what_is_held_back_is_not_late() {
    for (late, tells) in [(false, true), (true, false)] {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(AWARDS_FILE), r#"{"version":2,"notified":[]}"#).unwrap();
        let told = Arc::new(Told::default());
        let app = App::with(&home, &told);
        app.machine.send(Event::PageListens);
        let status = || StatusForm { delayed: usize::from(late), held_back: 1, ..StatusForm::default() };
        let contents = |sessions| Some(Contents { held_back: 1, ..booked(sessions) });
        told.tell(status(), contents(&[]), Some(1));
        app.until(|state| state.won().is_some()).await;
        says(&home, COPY, r#"{"version":5,"notified":[],"kept":[]}"#).await;
        told.tell(status(), contents(&["a"]), Some(2));
        app.until_won("dayTokens-1000000").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let asked: Vec<String> = app.notices.0.lock().unwrap().iter().flat_map(|(_, ids)| ids.clone()).collect();
        assert!(asked.contains(&"sessions-1".to_string()), "all others are told: {asked:?}");
        assert_eq!(asked.contains(&"dayTokens-1000000".to_string()), tells, "late: {late}");
    }
}
