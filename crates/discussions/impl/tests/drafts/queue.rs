use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

struct SourceOwner;
type Check = Box<dyn Fn() -> Option<Pin> + Send>;

struct Pin(Option<Sender<()>>);
impl Drop for Pin {
    fn drop(&mut self) {
        if let Some(released) = self.0.take() {
            let _ = released.send(());
        }
    }
}

impl Authority for SourceOwner {
    type Grant = Check;
    type Guard<'a> = Pin;

    fn lock<'a>(&'a self, grant: &'a Check, _: &Operation) -> Option<(Subject, Pin)> {
        Some((Subject::User, grant()?))
    }
}

#[test]
fn source_checks_for_reads_and_replays_let_other_workspaces_use_the_store() {
    let home = tempdir().unwrap();
    let store = Store::open(&home.path().join("db"), SourceOwner).unwrap();
    let allow: Check = Box::new(|| Some(Pin(None)));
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
                let (resume, next) = channel::<bool>();
                let (done, completed) = channel();
                let checks = AtomicUsize::new(0);
                let check: Check = Box::new(move || {
                    let step = checks.fetch_add(1, Ordering::SeqCst) + 1;
                    if step == pause_at {
                        paused.send(()).unwrap();
                        return next.recv().unwrap().then_some(Pin(None));
                    }
                    assert!(step <= 2, "read-only operation ran a write gate");
                    Some(Pin(None))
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
                    let allow: Check = Box::new(|| Some(Pin(None)));
                    let mut answer = None;
                    db.execute(&allow, &other, |reply| answer = Some(reply))
                        .unwrap();
                    done.send(answer.unwrap()).unwrap();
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

#[test]
fn waiting_for_a_write_releases_the_pin_and_checks_revocation_before_proceeding() {
    let home = tempdir().unwrap();
    let db = &Store::open(&home.path().join("db"), SourceOwner).unwrap();
    let (holding, started) = channel();
    let (proceed, ready) = channel();
    let (dropped, released) = channel();
    let calls = AtomicUsize::new(0);
    let write: Check = Box::new(move || {
        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
            holding.send(()).unwrap();
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        Some(Pin(None))
    });
    let calls = AtomicUsize::new(0);
    let read: Check = Box::new(move || {
        (calls.fetch_add(1, Ordering::SeqCst) == 0).then(|| Pin(Some(dropped.clone())))
    });
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            db.execute(&write, &on(&target(), create(None, "k", "note")), |reply| {
                reply.unwrap();
            })
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let reader = scope.spawn(move || {
            db.execute(
                &read,
                &on(&target(), Request::List { before: None }),
                |_| panic!("leaked page"),
            )
        });
        released.recv_timeout(Duration::from_secs(5)).unwrap();
        proceed.send(()).unwrap();
        writer.join().unwrap().unwrap();
        assert_eq!(reader.join().unwrap(), Err(Failure::Denied));
    });
}
