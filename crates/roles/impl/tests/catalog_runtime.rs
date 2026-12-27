//! The catalog at work on the runtime, through what the app's doors hold:
//! against fake ports under paused time — in what order the folder is asked,
//! that an ask waits for the read, that every call to a port comes back as
//! an event, a panic included, and that a boot read with no answer leaves
//! the folder unread rather than every reader waiting — and on a real role
//! folder, where its files land. The rules themselves are tested on plain
//! `update` and `work`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keepdeck_roles::domain::catalog::{Fingerprint, Problem};
use keepdeck_roles::domain::file::{content_of, FolderFault, RoleFile};
use keepdeck_roles::domain::machine::{Caller, ChangeForm, CommandForm, FormFault, PutMode, Refusal, RoleCatalog, RoleFolder, WriteStatus};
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

    fn put(&self, id: &str, content: &str, mode: PutMode) -> Result<WriteStatus, String> {
        self.heard(Call::Put(id.into()));
        if self.refuses.lock().unwrap().as_ref() == Some(&Call::Put(id.into())) {
            return Err("disk full".into());
        }
        let mut files = self.files.lock().unwrap();
        if mode == PutMode::Create && files.iter().any(|file| file.id == id) {
            return Ok(WriteStatus::AlreadyExists);
        }
        files.retain(|file| file.id != id);
        files.push(RoleFile { id: id.into(), bytes: content.as_bytes().to_vec() });
        Ok(WriteStatus::Applied)
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        self.heard(Call::Delete(id.into()));
        self.files.lock().unwrap().retain(|file| file.id != id);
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
    Catalog::start(Arc::clone(fake) as Arc<dyn RoleFolder>)
}

/// A role made under `label`, whose id it makes.
fn create(label: &str) -> ChangeForm {
    let shape = Shape::DEFAULT;
    ChangeForm::Create { label: label.into(), summary: "writes the docs".into(), core: String::new(), details: "You WRITE.".into(), shape }
}

/// Done, under `id`.
fn done(id: &str) -> Asked {
    Asked::Done { id: id.into() }
}

/// The calls heard so far.
fn drained(heard: &mut mpsc::UnboundedReceiver<Call>) -> Vec<Call> {
    let mut calls = Vec::new();
    while let Ok(call) = heard.try_recv() {
        calls.push(call);
    }
    calls
}

#[tokio::test(start_paused = true)]
async fn an_ask_is_answered_once_its_write_is_read_back() {
    let (fake, mut heard) = Fake::new();
    let catalog = started(&fake);
    let mut told = subscribed(&catalog);
    assert_eq!(catalog.ask(Caller::Person, create("docs")).await, done("docs"));
    assert_eq!(drained(&mut heard), [Call::Read, Call::Put("docs".into()), Call::Read]);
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
    assert_eq!(drained(&mut heard), [Call::Read], "nothing is written");
    // What the deck's panes hold reaches the judge too.
    let holding = Caller::Agent { seat: Seat::at("lead"), held: vec![Seat::at("board-1")] };
    assert_eq!(catalog.ask(holding, create("board")).await, Asked::Refused { refusal: Refusal::Held });
    // A lead's seat may make one, granting what it asks.
    let lead = Caller::Agent { seat: Seat::at("lead"), held: Vec::new() };
    let shape = Shape { grants: [Capability::ManageBoard].into_iter().collect(), ..Shape::DEFAULT };
    let board = ChangeForm::Create { label: "Board".into(), summary: "runs the board".into(), core: String::new(), details: "You RUN it.".into(), shape: shape.clone() };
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
    assert_eq!(drained(&mut heard), [Call::Put("docs".into()), Call::Read]);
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
    assert_eq!(drained(&mut heard), [], "nothing is written after the late answer");
}

fn command(label: &str, implements: Option<&str>, standing: Option<&str>, grants: Option<&str>) -> CommandForm {
    CommandForm {
        label: label.into(),
        summary: "reads deeply".into(),
        core: Some("You READ.".into()),
        charter: String::new(),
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
    assert_eq!(drained(&mut heard), [Call::Read], "nothing is written");
    // A form that reads is asked as its caller: a working role makes none.
    let worker = Caller::Agent { seat: Seat::at("impl-1"), held: Vec::new() };
    let refused = Asked::Refused { refusal: Refusal::Power(PowerRefusal::MayNot { power: Capability::CreateRoles }) };
    assert_eq!(catalog.create(worker, command("Deep Reviewer", Some("reviewer"), None, None)).await, CommandAsked::Asked { asked: refused, revision: None });
    // A lead makes it, at the pseudonym it implements, granting what it names.
    let form = command("Deep Reviewer", Some("reviewer"), None, Some("manageBoard"));
    let made = catalog.create(lead.clone(), form.clone()).await;
    assert_eq!(made, CommandAsked::Asked { asked: done("deep-reviewer"), revision: Some(1) });
    let shown = told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "deep-reviewer")).await;
    assert_eq!(shown.revision, 1);
    let role = shown.roles.iter().find(|role| role.id == "deep-reviewer").unwrap();
    assert_eq!(role.texts.charter, ["You READ."]);
    assert_eq!(role.texts.core_lines, 1);
    assert_eq!((role.pseudonym.as_str(), role.grants.iter().collect::<Vec<_>>()), ("reviewer", vec![Capability::ManageBoard]));

    // Reusing the id and even the exact contents still needs a newer snapshot.
    assert_eq!(catalog.ask(Caller::Person, ChangeForm::Remove { id: role.id.clone() }).await, done(&role.id));
    let remade = catalog.create(lead, form).await;
    assert_eq!(remade, CommandAsked::Asked { asked: done(&role.id), revision: Some(3) });
    let again = told_until(&mut told, |catalog| catalog.roles == shown.roles && catalog.revision > shown.revision).await;
    assert_eq!(again.revision, 3);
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
    assert_eq!(drained(&mut heard), [Call::Read]);
    assert_eq!(heard.recv().await, Some(Call::Put("docs".into())));
    assert_eq!(heard.recv().await, Some(Call::Read), "the read back, held");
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
    assert_eq!(catalog.create(agent, command("Zeta", None, None, None)).await, CommandAsked::Asked { asked: Asked::NotSent, revision: None });
    assert_eq!(drained(&mut heard), [Call::Read, Call::Put("docs".into()), Call::Read], "nothing is written past it");
}

#[tokio::test(start_paused = true)]
async fn a_page_that_subscribes_after_the_read_is_told_the_catalog_at_once() {
    let (fake, _heard) = Fake::new();
    let catalog = started(&fake);
    assert_eq!(catalog.ask(Caller::Person, ChangeForm::Remove { id: "nothing".into() }).await, done("nothing"));
    let told = subscribed(&catalog);
    assert!(told.borrow().as_ref().is_some_and(|catalog| catalog.writable));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_create_preserves_and_reads_a_role_file_added_after_the_catalog_loaded() {
    for name in ["docs.json", "docs.JSON"] {
        let tmp = tempfile::tempdir().unwrap();
        let catalog = Catalog::start_at(tmp.path());
        let mut told = subscribed(&catalog);
        told_until(&mut told, |_| true).await;

        let path = tmp.path().join(name);
        let original = r#"{"label":"Docs","summary":"reviews docs","charter":["Review the docs."]}"#;
        std::fs::write(&path, original).unwrap();
        let lead = Caller::Agent { seat: Seat::at("lead"), held: Vec::new() };
        let answer = catalog.create(lead, command("Docs", None, None, None)).await;
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
        assert_eq!(answer, CommandAsked::Asked { asked: Asked::Refused { refusal: Refusal::Taken }, revision: Some(1) });
        let visible = catalog.judge(|roles| roles.iter().any(|role| role.id == "docs" && role.texts.summary == "reviews docs")).await;
        assert!(visible.verdict, "{name} must be visible when the refusal arrives");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalog_keeps_its_files_in_the_role_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("roles");

    let catalog = Catalog::start_at(&root);
    let mut told = subscribed(&catalog);
    let peer = Shape { place: Place::Declares { standing: DeclaredStanding::Peer, repeatable: false }, grants: [Capability::ManageBoard].into_iter().collect() };
    let typed = ChangeForm::Create { label: " Docs ".into(), summary: "writes the docs".into(), core: "You WRITE.\n".into(), details: "\nYou do not ship.".into(), shape: peer.clone() };
    assert_eq!(catalog.ask(Caller::Person, typed).await, done("docs"));
    let texts = RoleTexts { label: "Docs".into(), summary: "writes the docs".into(), charter: vec!["You WRITE.".into(), "You do not ship.".into()], core_lines: 1 };
    assert_eq!(std::fs::read_to_string(root.join("docs.json")).unwrap(), content_of(&texts, Some(&peer)));
    let shown = told_until(&mut told, |catalog| catalog.roles.iter().any(|role| role.id == "docs")).await;
    assert_eq!(shown.roles.iter().find(|role| role.id == "docs").map(|role| &role.grants), Some(&peer.grants), "its grants read back");

    let relaunched = Catalog::start_at(&root);
    let mut told = subscribed(&relaunched);
    let shown = told_until(&mut told, |_| true).await;
    assert_eq!(shown.roles.iter().find(|role| role.id == "docs").map(|role| &role.texts), Some(&texts), "its core too");
}
