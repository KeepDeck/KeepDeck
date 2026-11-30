//! The catalog at work on the runtime, through what the app's doors hold:
//! against fake ports under paused time — in what order the folder is asked,
//! that an ask waits for the read, that every call to a port comes back as
//! an event, a panic included, and that a boot read with no answer leaves
//! the folder unread rather than every reader waiting — and on a real role
//! folder, where its files and its fingerprint land. The rules themselves
//! are tested on plain `update` and `work`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_roles::domain::catalog::{Fingerprint, Problem};
use keepdeck_roles::domain::file::{content_of, FolderFault, RoleFile};
use keepdeck_roles::domain::machine::{BriefedStore, Caller, ChangeForm, CommandForm, FormFault, Refusal, RoleCatalog, RoleFolder};
use keepdeck_roles::domain::role::{Capability, DeclaredStanding, Place, PowerRefusal, RoleTexts, Shape};
use keepdeck_roles::domain::roster::{self, Seat};
use keepdeck_roles::infrastructure::handler::LOAD_LIMIT;
use keepdeck_roles::infrastructure::publisher::CatalogSink;
use keepdeck_roles::infrastructure::{Asked, Catalog, CommandAsked, Judged, ASK_PATIENCE};
use tokio::sync::{mpsc, watch};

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
/// its word when a gate is set; a call named in `panics` panics, and a write
/// named in `refuses` is refused.
struct Fake {
    calls: mpsc::UnboundedSender<Call>,
    files: Mutex<Vec<RoleFile>>,
    gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    panics: Mutex<Option<Call>>,
    refuses: Mutex<Option<Call>>,
}

impl Fake {
    fn new() -> (Arc<Fake>, mpsc::UnboundedReceiver<Call>) {
        let (calls, heard) = mpsc::unbounded_channel();
        (Arc::new(Fake { calls, files: Mutex::default(), gate: Mutex::default(), panics: Mutex::default(), refuses: Mutex::default() }), heard)
    }

    fn heard(&self, call: Call) {
        let _ = self.calls.send(call.clone());
        let panics = self.panics.lock().unwrap().as_ref() == Some(&call);
        if panics {
            panic!("the port panicked on {call:?}");
        }
    }

    /// The next read waits until the returned sender says so, or is dropped.
    fn gated(&self) -> std::sync::mpsc::Sender<()> {
        let (open, gate) = std::sync::mpsc::channel();
        *self.gate.lock().unwrap() = Some(gate);
        open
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
        if self.refuses.lock().unwrap().as_ref() == Some(&Call::Put(id.into())) {
            return Err("disk full".into());
        }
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

/// The page: the catalog it was last told.
struct Page(watch::Sender<Option<RoleCatalog>>);

impl CatalogSink for Page {
    fn send(&self, catalog: RoleCatalog) {
        self.0.send_replace(Some(catalog));
    }
}

fn subscribed(catalog: &Catalog) -> watch::Receiver<Option<RoleCatalog>> {
    let (page, told) = watch::channel(None);
    catalog.subscribe(Arc::new(Page(page)));
    told
}

/// The first catalog the page is told that `holds`.
async fn told_until(told: &mut watch::Receiver<Option<RoleCatalog>>, holds: impl Fn(&RoleCatalog) -> bool) -> RoleCatalog {
    told.wait_for(|catalog| catalog.as_ref().is_some_and(&holds)).await.expect("the catalog").clone().unwrap()
}

fn started(fake: &Arc<Fake>) -> Catalog {
    Catalog::start(Arc::clone(fake) as Arc<dyn RoleFolder>, Arc::clone(fake) as Arc<dyn BriefedStore>)
}

/// A role made under `label`, whose id it makes.
fn create(label: &str) -> ChangeForm {
    let shape = Shape::DEFAULT;
    ChangeForm::Create { label: label.into(), summary: "writes the docs".into(), charter: "You WRITE.".into(), shape }
}

/// Done, under `id`.
fn done(id: &str) -> Asked {
    Asked::Done { id: id.into() }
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
    let mut told = subscribed(&catalog);
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, done("docs"));
    assert_eq!(drained(&mut heard), [Call::Read, Call::LoadBriefed, Call::Put("docs".into()), Call::Read]);
    told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "docs")).await;
    assert_eq!(catalog.ask(Caller::Person, ChangeForm::Remove { id: "docs".into() }).await, done("docs"));
    assert_eq!(drained(&mut heard), [Call::Delete("docs".into()), Call::Read]);
}

#[tokio::test(start_paused = true)]
async fn an_ask_is_judged_as_the_caller_it_names() {
    let (fake, mut heard) = Fake::new();
    let catalog = started(&fake);
    let mut told = subscribed(&catalog);
    let worker = Caller::Agent { seat: Seat::at("impl-1"), held: Vec::new() };
    assert_eq!(catalog.ask(worker, create("docs")).await, Asked::Refused { refusal: Refusal::Power(PowerRefusal::MayNot { power: Capability::CreateRoles }) });
    assert_eq!(drained(&mut heard), [Call::Read, Call::LoadBriefed], "nothing is written");
    // What the deck's panes hold reaches the judge too.
    let holding = Caller::Agent { seat: Seat::at("lead"), held: vec![Seat::at("board-1")] };
    assert_eq!(catalog.ask(holding, create("board")).await, Asked::Refused { refusal: Refusal::Held });
    // A lead's seat may make one, granting what it asks.
    let lead = Caller::Agent { seat: Seat::at("lead"), held: Vec::new() };
    let shape = Shape { grants: [Capability::ManageBoard].into_iter().collect(), ..Shape::DEFAULT };
    let board = ChangeForm::Create { label: "Board".into(), summary: "runs the board".into(), charter: "You RUN it.".into(), shape: shape.clone() };
    assert_eq!(catalog.ask(lead, board).await, done("board"));
    let shown = told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "board")).await;
    assert_eq!(shown.roles.iter().find(|role| role.id == "board").map(|role| &role.grants), Some(&shape.grants));
}

#[tokio::test(start_paused = true)]
async fn a_door_s_question_waits_for_the_read_and_names_the_catalog_the_page_is_told() {
    let (fake, mut heard) = Fake::new();
    let open = fake.gated();
    let catalog = Arc::new(started(&fake));
    assert_eq!(heard.recv().await, Some(Call::Read));
    let asked = tokio::spawn({
        let catalog = Arc::clone(&catalog);
        async move { catalog.judge(|roles| roster::open_to(roles, &[])).await }
    });
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(!asked.is_finished(), "nothing to judge against while the folder is read");
    open.send(()).unwrap();
    let Judged { catalog: name, verdict } = asked.await.unwrap();
    let mut told = subscribed(&catalog);
    let shown = told_until(&mut told, |_| true).await;
    assert_eq!(name, Fingerprint::of(&shown.roles));
    let addresses: Vec<String> = verdict.into_iter().map(|open| open.address).collect();
    assert_eq!(addresses, ["lead", "peer-1"]);
}

#[tokio::test(start_paused = true)]
async fn an_ask_put_before_the_read_waits_for_it() {
    let (fake, mut heard) = Fake::new();
    let open = fake.gated();
    let catalog = Arc::new(started(&fake));
    assert_eq!(heard.recv().await, Some(Call::Read));
    let answer = tokio::spawn({
        let catalog = Arc::clone(&catalog);
        async move { catalog.ask(Caller::Person, create("docs")).await }
    });
    // The ask reaches the machine's mailbox while the read is held — ahead
    // of the read's answer — and nothing is written. (Paused time does not
    // move while blocking work is under way, so no sleep could stand here.)
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert_eq!(drained(&mut heard), [], "nothing is written before the read");
    open.send(()).unwrap();
    assert_eq!(answer.await.unwrap(), done("docs"));
    assert_eq!(drained(&mut heard), [Call::LoadBriefed, Call::Put("docs".into()), Call::Read]);
}

#[tokio::test(start_paused = true)]
async fn a_write_that_panicked_is_answered_as_failed() {
    let (fake, _heard) = Fake::new();
    *fake.panics.lock().unwrap() = Some(Call::Put("docs".into()));
    let catalog = started(&fake);
    let refused = Asked::Refused { refusal: Refusal::WriteFailed { fault: FolderFault::NoAnswer } };
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, refused);
    assert_eq!(catalog.ask(Caller::Person, create("zeta")).await, done("zeta"), "the queue goes on");
}

#[tokio::test(start_paused = true)]
async fn a_write_the_folder_refused_is_answered_with_what_it_said() {
    let (fake, _heard) = Fake::new();
    *fake.refuses.lock().unwrap() = Some(Call::Put("docs".into()));
    let catalog = started(&fake);
    let refused = Asked::Refused { refusal: Refusal::WriteFailed { fault: FolderFault::Failed { detail: "disk full".into() } } };
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, refused);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_panicked_at_boot_leaves_the_folder_unreadable() {
    let (fake, _heard) = Fake::new();
    *fake.panics.lock().unwrap() = Some(Call::Read);
    let catalog = started(&fake);
    let mut told = subscribed(&catalog);
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, Asked::Refused { refusal: Refusal::FolderUnreadable });
    let shown = told_until(&mut told, |_| true).await;
    assert_eq!(shown.problems, [Problem::FolderUnreadable { fault: FolderFault::NoAnswer }]);
    assert!(!shown.writable);
}

#[tokio::test(start_paused = true)]
async fn a_boot_read_with_no_answer_leaves_the_folder_unread_and_nobody_waiting() {
    let (fake, mut heard) = Fake::new();
    let open = fake.gated();
    let catalog = started(&fake);
    let told = subscribed(&catalog);
    assert_eq!(heard.recv().await, Some(Call::Read));
    // Paused time does not move by itself while the read blocks: moved here.
    tokio::time::advance(LOAD_LIMIT - Duration::from_secs(1)).await;
    assert!(told.borrow().is_none(), "within the limit, the page still waits");
    tokio::time::advance(Duration::from_secs(1)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    let shown = told.borrow().clone().expect("the page is told once the limit passed");
    assert_eq!(shown.problems, [Problem::FolderUnreadable { fault: FolderFault::NoAnswer }]);
    assert!(!shown.writable, "nothing is written over a folder never seen");
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, Asked::Refused { refusal: Refusal::FolderUnreadable });
    // The read answers late: the folder stays as it was counted.
    open.send(()).unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, Asked::Refused { refusal: Refusal::FolderUnreadable });
    assert_eq!(drained(&mut heard), [Call::LoadBriefed]);
}

fn command(label: &str, implements: Option<&str>, standing: Option<&str>, grants: Option<&str>) -> CommandForm {
    CommandForm {
        label: label.into(),
        summary: "reads deeply".into(),
        charter: "You READ.".into(),
        implements: implements.map(str::to_string),
        standing: standing.map(str::to_string),
        repeatable: None,
        grants: grants.map(str::to_string),
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_s_create_is_read_before_it_is_asked_then_judged_as_its_caller() {
    let (fake, mut heard) = Fake::new();
    let catalog = started(&fake);
    let mut told = subscribed(&catalog);
    told_until(&mut told, |_| true).await;
    let lead = Caller::Agent { seat: Seat::at("lead"), held: Vec::new() };
    // A fault of the form asks nothing.
    let both = catalog.create(lead.clone(), command("Deep Reviewer", Some("reviewer"), Some("peer"), None)).await;
    assert_eq!(both, CommandAsked::BadForm { fault: FormFault::BothPlaces });
    assert_eq!(drained(&mut heard), [Call::Read, Call::LoadBriefed], "nothing is written");
    // A form that reads is asked as its caller: a working role makes none.
    let worker = Caller::Agent { seat: Seat::at("impl-1"), held: Vec::new() };
    let refused = Asked::Refused { refusal: Refusal::Power(PowerRefusal::MayNot { power: Capability::CreateRoles }) };
    assert_eq!(catalog.create(worker, command("Deep Reviewer", Some("reviewer"), None, None)).await, CommandAsked::Asked { asked: refused });
    // A lead makes it, at the pseudonym it implements, granting what it names.
    let made = catalog.create(lead, command("Deep Reviewer", Some("reviewer"), None, Some("manageBoard"))).await;
    assert_eq!(made, CommandAsked::Asked { asked: done("deep-reviewer") });
    let shown = told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "deep-reviewer")).await;
    let role = shown.roles.iter().find(|role| role.id == "deep-reviewer").unwrap();
    assert_eq!((role.pseudonym.as_str(), role.grants.iter().collect::<Vec<_>>()), ("reviewer", vec![Capability::ManageBoard]));
}

/// The next call heard, the fingerprint's save left out: it runs beside
/// the rest, in no order with it.
async fn next_call(heard: &mut mpsc::UnboundedReceiver<Call>) -> Call {
    loop {
        let call = heard.recv().await.expect("a call");
        if call != Call::SaveBriefed {
            return call;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn an_ask_not_answered_in_time_is_said_unanswered_and_still_lands() {
    let (fake, mut heard) = Fake::new();
    let catalog = Arc::new(started(&fake));
    let mut told = subscribed(&catalog);
    told_until(&mut told, |_| true).await;
    // The read back after the write holds.
    let open = fake.gated();
    let asking = tokio::spawn({
        let catalog = Arc::clone(&catalog);
        async move { catalog.ask(Caller::Person, create("docs")).await }
    });
    assert_eq!(drained(&mut heard), [Call::Read, Call::LoadBriefed]);
    assert_eq!(next_call(&mut heard).await, Call::Put("docs".into()));
    assert_eq!(next_call(&mut heard).await, Call::Read, "the read back, held");
    // Paused time does not move by itself while the read blocks: moved here.
    tokio::time::advance(ASK_PATIENCE - Duration::from_secs(1)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(!asking.is_finished(), "within its patience, the caller waits");
    tokio::time::advance(Duration::from_secs(1)).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(asking.is_finished(), "past its patience, the caller is answered");
    assert_eq!(asking.await.unwrap(), Asked::Unanswered);
    // The ask ran on, and asked again it is judged against what landed.
    open.send(()).unwrap();
    told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "docs")).await;
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, Asked::Refused { refusal: Refusal::Taken });
}

/// A page whose end breaks on the second catalog it is told, and takes the
/// rest: the publisher breaks with it, the machine alive.
#[derive(Default)]
struct BreaksOnce(AtomicU32);

impl CatalogSink for BreaksOnce {
    fn send(&self, _: RoleCatalog) {
        if self.0.fetch_add(1, Ordering::SeqCst) + 1 == 2 {
            panic!("the page's end broke");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_catalog_the_page_is_told_no_more_takes_no_change() {
    let (fake, mut heard) = Fake::new();
    let catalog = started(&fake);
    let page = Arc::new(BreaksOnce::default());
    catalog.subscribe(Arc::clone(&page) as Arc<dyn CatalogSink>);
    // The catalog of the first change breaks the page's end: the page is
    // told the catalog stopped, and nothing more.
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, done("docs"));
    while page.0.load(Ordering::SeqCst) < 3 {
        tokio::task::yield_now().await;
    }
    assert_eq!(catalog.ask(Caller::Person, create("zeta")).await, Asked::NotSent);
    let agent = Caller::Agent { seat: Seat::at("lead"), held: Vec::new() };
    assert_eq!(catalog.ask(agent.clone(), create("zeta")).await, Asked::NotSent);
    // A command's form is read before the catalog is asked: its fault is
    // the arguments', said all the same; a form that reads is not sent.
    let both = catalog.create(agent.clone(), command("Zeta", Some("reviewer"), Some("peer"), None)).await;
    assert_eq!(both, CommandAsked::BadForm { fault: FormFault::BothPlaces });
    assert_eq!(catalog.create(agent, command("Zeta", None, None, None)).await, CommandAsked::Asked { asked: Asked::NotSent });
    assert_eq!(drained(&mut heard), [Call::Read, Call::LoadBriefed, Call::Put("docs".into()), Call::Read], "nothing is written past it");
}

#[tokio::test(start_paused = true)]
async fn a_page_that_subscribes_after_the_read_is_told_the_catalog_at_once() {
    let (fake, _heard) = Fake::new();
    let catalog = started(&fake);
    assert_eq!(catalog.ask(Caller::Person, ChangeForm::Remove { id: "nothing".into() }).await, done("nothing"));
    let told = subscribed(&catalog);
    assert!(told.borrow().as_ref().is_some_and(|catalog| catalog.writable));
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

    let catalog = Catalog::start_at(&root);
    let mut told = subscribed(&catalog);
    let peer = Shape { place: Place::Declares { standing: DeclaredStanding::Peer, repeatable: false }, grants: [Capability::ManageBoard].into_iter().collect() };
    let typed = ChangeForm::Create { label: " Docs ".into(), summary: "writes the docs".into(), charter: "You WRITE.\n\nYou do not ship.".into(), shape: peer.clone() };
    assert_eq!(catalog.ask(Caller::Person, typed).await, done("docs"));
    let texts = RoleTexts { label: "Docs".into(), summary: "writes the docs".into(), charter: vec!["You WRITE.".into(), "You do not ship.".into()] };
    assert_eq!(std::fs::read_to_string(root.join("docs.json")).unwrap(), content_of(&texts, Some(&peer)));
    let shown = told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "docs")).await;
    assert_eq!(shown.roles.iter().find(|role| role.id == "docs").map(|role| &role.grants), Some(&peer.grants), "its grants read back");
    assert!(shown.brief_owed, "a new role owes the teams a brief");
    let owed = shown.fingerprint.clone();
    until("the first launch's fingerprint is stored", || stored().is_some_and(|stored| stored != owed)).await;

    assert!(!catalog.rebriefed("not a fingerprint"));
    assert!(catalog.rebriefed(owed.as_str()));
    until("the brief's fingerprint is stored", || stored() == Some(owed.clone())).await;
    told_until(&mut told, |catalog| !catalog.brief_owed).await;

    let relaunched = Catalog::start_at(&root);
    let mut told = subscribed(&relaunched);
    let shown = told_until(&mut told, |_| true).await;
    assert!(!shown.brief_owed, "a launch is not a change");
    assert!(shown.roles.iter().any(|role| role.id == "docs"));
}
