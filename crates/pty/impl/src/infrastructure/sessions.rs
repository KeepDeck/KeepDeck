//! The sessions machine, running: its handler, the session table that owns
//! the processes, the spawn door with the start boundary and the route of a
//! session's output for its mode, and the doors that stop a session, write to
//! it, resize it and ask who a caller speaks for.
//! Its rules are [`crate::domain::sessions`]; a row's tag is the word of
//! whoever builds the machine for whose session it is.

use super::boundary::{Boundary, NotStarted};
use super::delivery::{deliver, drain, end_after_fall, forward, DeliveryEnd};
use super::output::{OutputQueue, OUTPUT_CAP_BYTES};
use super::reader;
use super::table::Table;
use crate::domain::mode::{when_full, Refused, SessionMode, Writer};
use crate::domain::screens::Screens;
use crate::domain::sessions::{
    self, CallerPlace, CallerRefusal, CallerVerdict, Door, Effect, Event, Named, Over,
    Secret, Sessions, CALLER_WAIT,
};
use crate::domain::wire::{resolve_command, SessionEvent, SpawnSpec, Stopped};
use keepdeck_fsm_runtime::{supervised, Effects, Events, Runtime};
use keepdeck_lifecycle_api::{AttemptId, PaneId, SessionId};
use keepdeck_pty::{ExitInfo, PtyOutput, PtySession, PtySpec, StopSignal, TermSize};
use serde::Serialize;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ts_rs::TS;

pub type Machine<T> = Runtime<Sessions<T>, Event<T>>;

/// Why a write or a size did not reach a session's PTY: a code, for whoever
/// words it.
#[derive(Debug, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "pty/")]
pub enum NotDriven {
    /// The session takes nothing from this writer.
    Refused { refusal: Refused },
    /// The PTY did not take it: the system's error, as data.
    Pty { error: String },
}

impl NotDriven {
    fn pty(error: io::Error) -> NotDriven {
        NotDriven::Pty {
            error: error.to_string(),
        }
    }
}

/// The machine and what its handler and doors share.
#[derive(Clone)]
pub struct SessionMachine<T> {
    pub machine: Machine<T>,
    pub table: Arc<Table>,
    pub boundary: Arc<Boundary>,
    page_epoch: Arc<AtomicU64>,
    launching_page: Option<u64>,
    grace: Duration,
}

/// A supervisor can rule out a child before the spawn call. From that
/// call on it needs the original handle and a confirmed wait.
#[derive(Default)]
struct SpawnProgress {
    entered: AtomicBool,
    child: OnceLock<Arc<PtySession>>,
}

struct Spawned {
    id: SessionId,
    child: Arc<PtySession>,
    output: PtyOutput,
}

struct Handler {
    table: Arc<Table>,
}

impl<T: Send + 'static> Effects<Effect, Event<T>> for Handler {
    fn run(&mut self, effect: Effect, events: &Events<Event<T>>) {
        match effect {
            Effect::Term { id } => {
                if let Some(session) = self.table.get(SessionId(id)) {
                    let _ = session.signal_stop();
                }
            }
            Effect::Kill { id } => {
                let table = self.table.clone();
                events.spawn(async move {
                    // A handle already let go is a process already exited:
                    // its exit is on its way, if it has not come.
                    let sent = supervised(move || {
                        if let Some(session) = table.get(SessionId(id)) {
                            session.force_stop();
                        }
                        Ok(())
                    })
                    .await
                    .is_ok();
                    Some(Event::Killed { id, sent })
                });
            }
        }
    }
}

impl<T> SessionMachine<T>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    /// A native background operation shares the PTY pool without creating
    /// a terminal, inheriting a pane identity or touching the screen. The
    /// wait ends with its page, and with its `attempt` when it is for one.
    pub async fn acquire_service(
        &self,
        plan: &crate::domain::wire::SharedService,
        attempt: Option<AttemptId>,
    ) -> Result<super::ServiceLease, String> {
        let epoch = self.launch_epoch();
        let cancelled = || match attempt {
            Some(attempt) => self.check_since(epoch, attempt).is_err(),
            None => self.page_epoch.load(Ordering::Acquire) != epoch,
        };
        self.table.services.acquire(plan, cancelled).await
    }

    /// Whether a launch may go on: its page is still there and nothing
    /// cancelled its attempt.
    pub fn check(&self, attempt: AttemptId) -> Result<(), NotStarted> {
        self.check_since(self.launch_epoch(), attempt)
    }

    fn check_since(&self, epoch: u64, attempt: AttemptId) -> Result<(), NotStarted> {
        if self.page_epoch.load(Ordering::Acquire) != epoch {
            return Err(NotStarted::Cancelled);
        }
        self.boundary.check(attempt)
    }

    fn launch_epoch(&self) -> u64 {
        self.launching_page
            .unwrap_or_else(|| self.page_epoch.load(Ordering::Acquire))
    }

    /// Keep a preparatory operation's service through binding or rollback.
    pub async fn service_preparation(
        &self,
        plugin: String,
        handoff: String,
        begin: bool,
    ) -> Result<(), String> {
        self.table
            .services
            .preparation(plugin, handoff, begin)
            .await
    }

    /// Start the machine; whatever it stops is given `grace` between being
    /// asked and being made to. Call where a tokio runtime is entered.
    pub fn start(grace: Duration) -> SessionMachine<T> {
        let table = Arc::new(Table::default());
        let machine = Runtime::start(
            Sessions::new(grace),
            sessions::update,
            sessions::work,
            Handler {
                table: table.clone(),
            },
        );
        SessionMachine {
            machine,
            boundary: Arc::new(Boundary::for_table(&table)),
            table,
            page_epoch: Arc::default(),
            launching_page: None,
            grace,
        }
    }

    /// The app is going: every session goes with it, and none starts after
    /// ([`Table::shutdown`]).
    pub fn shutdown(&self) {
        self.table.shutdown(self.grace);
    }

    fn alive(&self) -> bool {
        self.machine.state().has_changed().is_ok()
    }

    /// Stop this exact session. Safe to ask again.
    pub fn stop(&self, session: SessionId) {
        self.machine.send(Event::Stop { id: session.0 });
    }

    /// Pin launches to the page that asked, before awaiting admission.
    pub fn for_current_page(&self) -> Self {
        Self {
            launching_page: Some(self.page_epoch.load(Ordering::Acquire)),
            ..self.clone()
        }
    }

    /// The page that started the sessions is gone: every live one is
    /// stopped, of either mode ([`Event::PageGone`]).
    pub fn page_gone(&self) {
        self.page_epoch.fetch_add(1, Ordering::AcqRel);
        self.table.services.drop_preparations();
        self.machine.send(Event::PageGone);
    }

    /// Stop this exact session and answer only once it is over — exited,
    /// forced or unconfirmed.
    pub async fn stop_and_wait(&self, session: SessionId) -> Stopped {
        let mut states = self.machine.state();
        if !states.borrow().value.rows.contains_key(&session.0) {
            return Stopped::Unknown;
        }
        self.stop(session);
        let over = states
            .wait_for(|at| at.value.rows.get(&session.0).is_some_and(|row| row.over()))
            .await
            .map(|at| at.value.rows[&session.0].phase);
        match over {
            Ok(sessions::Phase::Over(Over::Exited | Over::Unconfirmed { exited_late: true })) => Stopped::Exited,
            Ok(sessions::Phase::Over(Over::Forced)) => Stopped::Forced,
            Ok(sessions::Phase::Over(Over::Unconfirmed { exited_late: false })) => Stopped::Unconfirmed,
            _ => Stopped::Unknown,
        }
    }

    /// Input from `writer`, for a session it may drive.
    pub fn write(&self, session: SessionId, bytes: &[u8], writer: Writer) -> Result<(), NotDriven> {
        self.driven(session, writer)?
            .write(bytes)
            .map_err(NotDriven::pty)
    }

    /// A new size from `writer`, for a session it may drive.
    pub fn resize(
        &self,
        session: SessionId,
        cols: u16,
        rows: u16,
        writer: Writer,
    ) -> Result<(), NotDriven> {
        self.driven(session, writer)?
            .resize(cols, rows)
            .map_err(NotDriven::pty)
    }

    /// The process `writer` may drive in `session`: a live one, and only by
    /// its one writer ([`sessions::Sessions::accepts`]).
    fn driven(&self, session: SessionId, writer: Writer) -> Result<Arc<PtySession>, NotDriven> {
        let accepts = self
            .machine
            .state()
            .borrow()
            .value
            .accepts(session.0, writer);
        accepts.map_err(|refusal| NotDriven::Refused { refusal })?;
        // A row live and a handle let go: its exit is being told.
        self.table.get(session).ok_or(NotDriven::Refused {
            refusal: Refused::NotLive,
        })
    }

    /// The pane a caller at `door` speaks for: the one whose live terminal
    /// process `peer` — as the kernel names it — stands in, when that
    /// terminal's session holds `secret` and the process the caller `named`,
    /// if any, belongs to that terminal too. Asked per request by whoever
    /// lets a caller act for a pane.
    ///
    /// An early caller is waited for, up to [`CALLER_WAIT`] in all, because
    /// one refused that early would stay refused: what the rule calls too
    /// early to judge is waited for — the spawns under way, the terminal's
    /// registration — and judged again, both processes located afresh,
    /// since a terminal may have ended meanwhile. What the spent wait means
    /// is the rule's ([`sessions::after_caller_wait`]).
    pub async fn caller(
        &self,
        peer: Option<u32>,
        secret: Option<&Secret>,
        named: Named<u32>,
        door: Door,
    ) -> Result<(PaneId, SessionId), CallerRefusal> {
        let deadline = tokio::time::Instant::now() + CALLER_WAIT;
        let locate = || {
            let place = peer.map_or(CallerPlace::Outside, |pid| self.table.locate(pid));
            (place, named.map(|pid| self.table.locate(pid)))
        };
        let mut states = self.machine.state();
        // A borrow of the state is a read lock the machine publishes under. So
        // the processes are located first, the table's lock and the kernel
        // asked with no borrow held, and each borrow ends with its statement:
        // one held across the wait would stop the machine publishing the very
        // row waited for.
        let (place, named) = locate();
        let mut verdict =
            sessions::judge_caller(&states.borrow().value, &place, secret, &named, door);
        if verdict == CallerVerdict::NotPlaced {
            drop(tokio::time::timeout_at(deadline, self.table.opened()).await);
            let (place, named) = locate();
            verdict = sessions::judge_caller(&states.borrow().value, &place, secret, &named, door);
        }
        if let CallerVerdict::NotRegistered(id) = verdict {
            let registered = states.wait_for(|at| at.value.rows.contains_key(&id));
            drop(tokio::time::timeout_at(deadline, registered).await);
            let (place, named) = locate();
            verdict = sessions::judge_caller(&states.borrow().value, &place, secret, &named, door);
        }
        sessions::after_caller_wait(verdict).map(|(pane, id)| (pane, SessionId(id)))
    }

    /// The spawn door, for an attempt its caller claimed: the start boundary,
    /// held across the OS spawn and the handle's transfer to the table; for a
    /// Pane session its screen, opened at the spec's size before any output;
    /// then the report to this machine, under `tag`, as the terminal of
    /// `pane` when it is one. Until the session ends, a Bytes session's
    /// output goes to `page`; a Pane session's to its screen, and the page
    /// hears only its exit.
    pub async fn open(
        &self,
        attempt: AttemptId,
        tag: T,
        pane: Option<PaneId>,
        spec: SpawnSpec,
        mut page: impl FnMut(SessionEvent) -> bool + Send + 'static,
        screens: Arc<dyn Screens>,
    ) -> Result<SessionId, NotStarted> {
        let epoch = self.launch_epoch();
        if self.page_epoch.load(Ordering::Acquire) != epoch {
            return Err(NotStarted::Cancelled);
        }
        let secret = spec.held_secret();
        if let Some(plan) = &spec.service {
            let recipe = serde_json::to_string(plan)
                .map_err(|_| NotStarted::Failed("invalid service recipe".into()))?;
            let allowed = match (pane.is_some(), spec.mode, &secret) {
                (true, SessionMode::Pane, Some(secret)) => !recipe.contains(secret.expose()),
                (false, SessionMode::Bytes, None) => {
                    spec.command.as_deref() == Some(plan.command.as_str())
                }
                _ => false,
            };
            if !allowed
                || spec.command.is_none()
                || plan.env.iter().any(|(key, _)| key.starts_with("KEEPDECK_"))
                || plan.client_arg_index.unwrap_or_default() > spec.args.len()
            {
                return Err(NotStarted::Failed(
                    "invalid shared pane or service recipe".into(),
                ));
            }
        }
        // A plugin opening the default shell without a command gets an
        // interactive terminal. Only the shell knows its job-control groups.
        let interactive = pane.is_none()
            && spec.mode == SessionMode::Pane
            && spec.command.is_none()
            && spec.args.is_empty();
        let command = resolve_command(spec.command, std::env::var("SHELL").ok());
        log::info!(
            "{}",
            spawn_line(
                &command,
                &spec.args,
                &spec.env,
                spec.cwd.as_deref(),
                secret.as_ref()
            )
        );
        let (mode, cols, rows) = (spec.mode, spec.cols, spec.rows);
        let mut pty = PtySpec {
            command,
            args: spec.args,
            env: spec.env,
            env_defaults: spec.env_defaults,
            cwd: spec.cwd.map(PathBuf::from),
            size: TermSize {
                cols: spec.cols,
                rows: spec.rows,
            },
        };
        let this = self.clone();
        let screen = screens.clone();
        // A service belongs to all the waiters. Never hold a launch
        // boundary lock or a blocking-pool thread while waiting for it.
        let lease = if let Some(plan) = &spec.service {
            this.boundary.check(attempt)?;
            let check = || this.check_since(epoch, attempt);
            Some(
                this.table
                    .services
                    .attach(plan, &pty, mode == SessionMode::Bytes, || check().is_err())
                    .await
                    .map_err(|why| check().err().unwrap_or(NotStarted::Failed(why)))?,
            )
        } else {
            None
        };
        let id = self.table.reserve();
        let retained = Arc::new(SpawnProgress::default());
        let worker = retained.clone();
        let result = supervised(move || {
            let mut spawned = None;
            let mut refused = None;
            let crossed = this.boundary.cross(attempt, || {
                // From the OS spawn until the handle is in the table, the
                // process may run where no terminal places it: an early
                // caller waits for this to end.
                if this.page_epoch.load(Ordering::Acquire) != epoch {
                    return Err("the launching page is gone".into());
                }
                let _opening = this.table.opening();
                // Even a host launched inside another terminal can carry a
                // bridge in its inherited environment. Keep only the
                // credentials explicitly issued to this client.
                let exclude: &[&str] =
                    if let (Some(service), Some(plan)) = (lease.as_ref(), spec.service) {
                        service.prepare(&mut pty, &plan)?;
                        &["KEEPDECK_"]
                    } else if interactive {
                        &["KEEPDECK_"]
                    } else {
                        &[]
                    };
                let stop = if interactive {
                    StopSignal::Hangup
                } else {
                    StopSignal::Terminate
                };
                worker.entered.store(true, Ordering::Release);
                let (session, output) =
                    PtySession::spawn_without(pty, exclude, stop).map_err(|e| e.to_string())?;
                let child = worker.child.get_or_init(|| Arc::new(session)).clone();
                if !this.alive() {
                    refused = Some(NotStarted::Failed("the sessions machine is gone".into()));
                } else if !this.table.track(id, &child, pane) {
                    refused = Some(NotStarted::Failed("the app is exiting".into()));
                }
                // Even a refused child crossed the boundary. Cancel must
                // keep waiting until we have the result of its reap.
                spawned = Some(Spawned { id, child, output });
                Ok(id)
            });
            let opened = match (crossed, spawned) {
                (Ok(_), Some(child)) => {
                    if let Some(reason) = refused {
                        Err(this.let_go(child, reason))
                    } else if this.page_epoch.load(Ordering::Acquire) != epoch {
                        Err(this.let_go(child, NotStarted::Cancelled))
                    } else {
                        this.screen(mode, cols, rows, child, &*screen)
                    }
                }
                (Err(why), _) => Err(why),
                (Ok(_), None) => Err(NotStarted::Unconfirmed(id)),
            };
            Ok((opened, lease))
        })
        .await;
        let (crossed, lease) = match result {
            Ok(answer) => answer,
            Err(_) if !retained.entered.load(Ordering::Acquire) => {
                return Err(NotStarted::Failed("the spawn worker stopped before launch".into()));
            }
            Err(_) => {
                let reason = self.worker_failed(id, retained.child.get().cloned()).await;
                if mode == SessionMode::Pane {
                    screens.release(id);
                }
                (Err(reason), None)
            }
        };
        let Spawned { child, output, .. } = match crossed {
            Ok(opened) => opened,
            Err(error) => {
                if let NotStarted::Unconfirmed(id) = &error {
                    // A refused screen or a cancelled page could still
                    // leave a child. Account for it under the original tag.
                    self.machine.send(Event::Registered { id: id.0, tag, secret: None, mode });
                    self.machine.send(Event::ReaderLost { id: id.0 });
                }
                if let Some(service) = lease {
                    service.release().await;
                }
                return Err(error);
            }
        };
        let cancelled = !self.boundary.registering(attempt, id);
        let sent = self.machine.send(Event::Registered {
            id: id.0,
            tag,
            secret: if cancelled { None } else { secret },
            mode,
        });
        // PageGone may have run before Registered. Once Registered is
        // queued, either this check or PageGone itself stops the row.
        if cancelled || self.page_epoch.load(Ordering::Acquire) != epoch {
            self.stop(id);
        }
        // The doors drive a session only once the machine has published its
        // row: until then the screen's answer to the program's first bytes,
        // or the page's first size, would be refused. So its output is read,
        // and its id handed out, only once the row is there.
        let mut states = self.machine.state();
        let published = sent
            && states
                .wait_for(|at| at.value.rows.contains_key(&id.0))
                .await
                .is_ok();
        if !published {
            // No machine to own the session: the app is going.
            return Err(self.unstart(mode, Spawned { id, child, output }, &*screens).await);
        }
        let runtime = tokio::runtime::Handle::current();
        if let Some(service) = &lease {
            let client = self.clone();
            service.on_loss(move || client.stop(id));
        }
        let (producer, events) = OutputQueue::new(OUTPUT_CAP_BYTES, when_full(mode)).split();
        reader::start(output, producer, self.grace);
        let this = self.clone();
        std::thread::spawn(move || {
            // A panic on the way — in the screen's glue, say — is caught, so
            // the session still leaves the table and its end is still told.
            let delivered = panic::catch_unwind(AssertUnwindSafe(|| match mode {
                SessionMode::Bytes => deliver(&events, &format!("session {}", id.0), &mut page),
                SessionMode::Pane => forward(&events, id, &*screens, &mut page),
            }));
            let end = delivered.unwrap_or(DeliveryEnd::Fell);
            let drained = if matches!(end, DeliveryEnd::ChannelGone | DeliveryEnd::Fell) {
                this.machine.send(Event::Unheard { id: id.0 });
                drain(&events)
            } else {
                None
            };
            // A callback can fail after consuming Exit. Only the child's
            // own wait result distinguishes that from losing the producer.
            let Some(status) = this.confirm_exit(id, &child) else { return };
            if matches!(end, DeliveryEnd::Fell | DeliveryEnd::ProducerGone) {
                let exited = if end == DeliveryEnd::ProducerGone { Some(status) } else { drained };
                let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                    end_after_fall(mode, id, &*screens, exited, &mut page)
                }));
            }
            let served_on = lease.is_some_and(|service| runtime.block_on(service.finish()));
            this.table.remove(id);
            this.machine.send(Event::Exited { id: id.0, served_on });
        });
        Ok(id)
    }

    /// Called only after delivery has consumed the exit or the reader
    /// has gone. A lost reader leaves the slot held until this same child
    /// is reaped. An unsuccessful second wait keeps the handle in the table.
    fn confirm_exit(&self, id: SessionId, session: &PtySession) -> Option<ExitInfo> {
        if !session.has_exited() {
            self.machine.send(Event::ReaderLost { id: id.0 });
        }
        session.wait_after_reader().map_err(|error| {
            log::warn!("session {}: exit still unconfirmed: {error}", id.0);
        }).ok()
    }

    /// The machine closed before publishing the row. Preserve cleanup
    /// uncertainty even if the blocking worker itself fails.
    async fn unstart(&self, mode: SessionMode, spawned: Spawned, screens: &dyn Screens) -> NotStarted {
        let this = self.clone();
        let id = spawned.id;
        let child = spawned.child.clone();
        let result = supervised(move || {
            Ok(this.let_go(spawned, NotStarted::Failed("the sessions machine is gone".into())))
        }).await;
        if mode == SessionMode::Pane {
            screens.release(id);
        }
        match result {
            Ok(reason) => reason,
            Err(_) => self.worker_failed(id, Some(child)).await,
        }
    }

    /// A worker failure proves nothing about the child. After it unwinds
    /// no reader remains. Only a wait on the retained handle can settle it.
    async fn worker_failed(&self, id: SessionId, child: Option<Arc<PtySession>>) -> NotStarted {
        let Some(child) = child else { return NotStarted::Unconfirmed(id) };
        child.force_stop();
        let waited = supervised(move || child.wait_after_reader().map_err(|e| e.to_string())).await;
        self.after_wait(id, waited.is_ok(), NotStarted::Failed("the spawn did not finish".into()))
    }
}

impl<T> SessionMachine<T> {
    fn screen(
        &self,
        mode: SessionMode,
        cols: u16,
        rows: u16,
        spawned: Spawned,
        screens: &dyn Screens,
    ) -> Result<Spawned, NotStarted> {
        if mode == SessionMode::Pane {
            let id = spawned.id;
            let opened = panic::catch_unwind(AssertUnwindSafe(|| screens.open(id, cols, rows)));
            if !matches!(opened, Ok(Ok(()))) {
                let reason = self.let_go(spawned, NotStarted::NoScreen);
                if opened.is_err() {
                    screens.release(id);
                }
                return Err(reason);
            }
        }
        Ok(spawned)
    }

    /// Stop an unpublished child even if the table has already drained.
    fn let_go(&self, spawned: Spawned, reason: NotStarted) -> NotStarted {
        let Spawned { id, child, output } = spawned;
        child.force_stop();
        let reaped = output.abandon(self.grace).or_else(|_| child.wait_after_reader());
        self.after_wait(id, reaped.is_ok(), reason)
    }

    fn after_wait(&self, id: SessionId, confirmed: bool, reason: NotStarted) -> NotStarted {
        if !confirmed {
            return NotStarted::Unconfirmed(id);
        }
        self.table.remove(id);
        reason
    }
}

/// The one line that settles "which build / which args did this pane get"
/// when a session-identity repro comes in. Env values stay private, the key
/// names are what debugging needs. The pane's secret is hidden by value
/// wherever it stands: it travels in the environment, but a plugin is handed
/// it too, and nothing keeps it out of an argument, a command or a folder.
/// So each argument is hidden as it is,
/// before quoting could change how a secret reads, and then the whole line.
fn spawn_line(
    command: &str,
    args: &[String],
    env: &[(String, String)],
    cwd: Option<&str>,
    secret: Option<&Secret>,
) -> String {
    let hide = |text: &str| match secret {
        Some(secret) => text.replace(secret.expose(), "<secret>"),
        None => text.to_string(),
    };
    let args: Vec<String> = args.iter().map(|arg| hide(arg)).collect();
    let keys: Vec<&str> = env.iter().map(|(key, _)| key.as_str()).collect();
    hide(&format!(
        "spawn: cmd={command} args={args:?} env={keys:?} cwd={cwd:?}"
    ))
}

#[cfg(all(test, unix))]
mod tests;
