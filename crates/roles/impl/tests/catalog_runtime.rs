//! The catalog's machine at work on the runtime: against fake ports under
//! paused time — in what order the folder is asked, that an ask waits for
//! the read, and that every call to a port comes back as an event, a panic
//! included — and on a real role folder, where its files and its
//! fingerprint land. The rules themselves are tested on plain `update` and
//! `work`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_fsm_runtime::request::Response;
use keepdeck_roles::domain::catalog::Fingerprint;
use keepdeck_roles::domain::file::{content_of, RoleFile};
use keepdeck_roles::domain::machine::{Ask, BriefedStore, Change, Event, Folder, Outcome, Refusal, RoleFolder};
use keepdeck_roles::domain::role::{RoleTexts, Shape};
use keepdeck_roles::infrastructure::{start, start_at, Requester};
use tokio::sync::mpsc;

/// What the catalog asked of its ports, in order.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Read,
    Put(String),
    Delete(String),
    LoadBriefed,
    SaveBriefed,
}

/// A folder in memory that says what it was asked. The next read waits for
/// its word when a gate is set; a call named in `panics` panics.
struct Fake {
    calls: mpsc::UnboundedSender<Call>,
    files: Mutex<Vec<RoleFile>>,
    gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    panics: Mutex<Option<Call>>,
}

impl Fake {
    fn new() -> (Arc<Fake>, mpsc::UnboundedReceiver<Call>) {
        let (calls, heard) = mpsc::unbounded_channel();
        (Arc::new(Fake { calls, files: Mutex::default(), gate: Mutex::default(), panics: Mutex::default() }), heard)
    }

    fn heard(&self, call: Call) {
        let _ = self.calls.send(call.clone());
        let panics = self.panics.lock().unwrap().as_ref() == Some(&call);
        if panics {
            panic!("the port panicked on {call:?}");
        }
    }
}

impl RoleFolder for Fake {
    fn read(&self) -> Result<Vec<RoleFile>, String> {
        self.heard(Call::Read);
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        Ok(self.files.lock().unwrap().clone())
    }

    fn put(&self, id: &str, content: &str) -> Result<(), String> {
        self.heard(Call::Put(id.into()));
        let mut files = self.files.lock().unwrap();
        files.retain(|file| file.id != id);
        files.push(RoleFile { id: id.into(), bytes: content.as_bytes().to_vec() });
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        self.heard(Call::Delete(id.into()));
        self.files.lock().unwrap().retain(|file| file.id != id);
        Ok(())
    }
}

impl BriefedStore for Fake {
    fn load(&self) -> Option<Fingerprint> {
        self.heard(Call::LoadBriefed);
        None
    }

    fn save(&self, _: &Fingerprint) -> Result<(), String> {
        self.heard(Call::SaveBriefed);
        Ok(())
    }
}

fn started(fake: &Arc<Fake>) -> Requester {
    start(Arc::clone(fake) as Arc<dyn RoleFolder>, Arc::clone(fake) as Arc<dyn BriefedStore>)
}

fn texts() -> RoleTexts {
    RoleTexts { label: "Docs".into(), summary: "writes the docs".into(), charter: vec!["You WRITE.".into()] }
}

fn create(id: &str) -> Change {
    Change::Create { id: id.into(), texts: texts(), shape: Shape::DEFAULT }
}

async fn asked(catalog: &Requester, change: Change) -> Response<Outcome> {
    catalog.request(|request| Event::Asked(Ask { request, change })).await
}

/// The calls heard so far, the fingerprint's save left out: it runs beside
/// the write, in no order with it, and nothing waits on it.
fn drained(heard: &mut mpsc::UnboundedReceiver<Call>) -> Vec<Call> {
    let mut calls = Vec::new();
    while let Ok(call) = heard.try_recv() {
        if call != Call::SaveBriefed {
            calls.push(call);
        }
    }
    calls
}

#[tokio::test(start_paused = true)]
async fn an_ask_is_answered_once_its_write_is_read_back() {
    let (fake, mut heard) = Fake::new();
    let catalog = started(&fake);
    assert_eq!(asked(&catalog, create("docs")).await, Response::Replied(Ok(())));
    assert_eq!(drained(&mut heard), [Call::Read, Call::LoadBriefed, Call::Put("docs".into()), Call::Read]);
    let state = catalog.machine().state().borrow().value.clone();
    assert!(state.catalog().unwrap().roles.iter().any(|role| role.id == "docs"));
    assert_eq!(asked(&catalog, Change::Remove { id: "docs".into() }).await, Response::Replied(Ok(())));
    assert_eq!(drained(&mut heard), [Call::Delete("docs".into()), Call::Read]);
}

#[tokio::test(start_paused = true)]
async fn an_ask_put_before_the_read_waits_for_it() {
    let (fake, mut heard) = Fake::new();
    let (open, gate) = std::sync::mpsc::channel();
    *fake.gate.lock().unwrap() = Some(gate);
    let catalog = started(&fake);
    assert_eq!(heard.recv().await, Some(Call::Read));
    let answer = tokio::spawn({
        let catalog = catalog.clone();
        async move { asked(&catalog, create("docs")).await }
    });
    let mut states = catalog.machine().state();
    states.wait_for(|at| at.value.waiting.len() == 1).await.expect("the ask queued");
    assert_eq!(drained(&mut heard), [], "nothing is written before the read");
    open.send(()).unwrap();
    assert_eq!(answer.await.unwrap(), Response::Replied(Ok(())));
    assert_eq!(drained(&mut heard), [Call::LoadBriefed, Call::Put("docs".into()), Call::Read]);
}

#[tokio::test(start_paused = true)]
async fn a_write_that_panicked_is_answered_as_failed() {
    let (fake, _heard) = Fake::new();
    *fake.panics.lock().unwrap() = Some(Call::Put("docs".into()));
    let catalog = started(&fake);
    let refused = Response::Replied(Err(Refusal::WriteFailed { detail: "the work panicked".into() }));
    assert_eq!(asked(&catalog, create("docs")).await, refused);
    assert_eq!(asked(&catalog, create("zeta")).await, Response::Replied(Ok(())), "the queue goes on");
}

#[tokio::test(start_paused = true)]
async fn a_read_that_panicked_at_boot_leaves_the_folder_unreadable() {
    let (fake, _heard) = Fake::new();
    *fake.panics.lock().unwrap() = Some(Call::Read);
    let catalog = started(&fake);
    assert_eq!(asked(&catalog, create("docs")).await, Response::Replied(Err(Refusal::FolderUnreadable)));
    let folder = catalog.machine().state().borrow().value.folder.clone();
    assert_eq!(folder, Folder::Unreadable { detail: "the work panicked".into() });
}

/// Wait, in real time, until `holds`.
async fn until(what: &str, holds: impl Fn() -> bool) {
    for _ in 0..500 {
        if holds() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what} never held");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalog_keeps_its_files_and_what_the_teams_were_briefed_with_in_the_role_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("roles");
    let briefed = root.join(".briefed");
    let stored = || std::fs::read_to_string(&briefed).ok().and_then(|text| Fingerprint::parse(&text));

    let catalog = start_at(&root);
    assert_eq!(asked(&catalog, create("docs")).await, Response::Replied(Ok(())));
    let written = std::fs::read_to_string(root.join("docs.json")).unwrap();
    assert_eq!(written, content_of(&texts(), Some(Shape::DEFAULT)));
    let state = catalog.machine().state().borrow().value.clone();
    let owed = state.rebrief().expect("a new role owes the teams a brief");
    until("the first launch's fingerprint is stored", || stored().is_some_and(|stored| stored != owed)).await;

    catalog.send(Event::Rebriefed { fingerprint: owed.clone() });
    until("the brief's fingerprint is stored", || stored() == Some(owed.clone())).await;

    let relaunched = start_at(&root);
    let mut states = relaunched.machine().state();
    let at = states.wait_for(|at| matches!(at.value.folder, Folder::Known { .. })).await.expect("read").clone();
    assert_eq!(at.value.rebrief(), None, "a launch is not a change");
    assert!(at.value.catalog().unwrap().roles.iter().any(|role| role.id == "docs"));
}
