use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

struct SourceOwner;
type Check = Box<dyn Fn() -> bool + Send>;

impl Authority for SourceOwner {
    type Grant = Check;
    type Guard<'a> = ();

    fn lock<'a>(&'a self, grant: &'a Check, _: &Operation) -> Option<(Subject, ())> {
        grant().then_some((Subject::User, ()))
    }
}

#[test]
fn source_checks_for_reads_and_replays_let_other_workspaces_use_the_store() {
    let home = tempdir().unwrap();
    let store = Store::open(&home.path().join("db"), SourceOwner).unwrap();
    let allow: Check = Box::new(|| true);
    let add = on(&target(), create(None, "saved", "note"));
    store
        .execute(&allow, &add, |reply| {
            assert!(matches!(reply, Ok(Reply::Draft(_))));
        })
        .unwrap();

    let mut other = target();
    other.resource.workspace = "other".into();
    let read = on(&target(), Request::List { before: None });
    for operation in [&read, &add] {
        for pause_at in [1, 2] {
            std::thread::scope(|scope| {
                let (paused, waiting) = channel();
                let (resume, next) = channel();
                let (done, completed) = channel();
                let checks = AtomicUsize::new(0);
                let check: Check = Box::new(move || {
                    let step = checks.fetch_add(1, Ordering::SeqCst) + 1;
                    if step == pause_at {
                        paused.send(()).unwrap();
                        return next.recv().unwrap();
                    }
                    assert!(step <= 2, "read-only operation ran a write gate");
                    true
                });
                let db = &store;
                let reader = scope.spawn(move || {
                    let mut visible = false;
                    let result = db.execute(&check, operation, |reply| {
                        visible = true;
                        reply.unwrap();
                    });
                    if pause_at == 1 {
                        result.unwrap();
                        assert!(visible);
                    } else {
                        assert_eq!(result, Err(Failure::Denied));
                        assert!(!visible);
                    }
                });
                waiting.recv_timeout(Duration::from_secs(5)).unwrap();
                let other = on(&other, Request::List { before: None });
                scope.spawn(move || {
                    let allow: Check = Box::new(|| true);
                    db.execute(&allow, &other, |reply| done.send(reply).unwrap())
                        .unwrap();
                });
                let result = completed.recv_timeout(Duration::from_secs(5));
                // Revoke on the final check. No private reply may escape.
                resume.send(pause_at == 1).unwrap();
                reader.join().unwrap();
                assert!(matches!(result, Ok(Ok(Reply::Drafts { items, .. })) if items.is_empty()));
            });
        }
    }
}
