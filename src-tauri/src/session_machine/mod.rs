//! The sessions machine in the app: one for the app, started at setup. Its
//! rules, its handler, its table and its doors are the PTY feature's
//! (`keepdeck_pty_sessions`); this module is the glue to the lifecycle — the
//! tag a row carries, the admission a launch passes before the feature's
//! spawn door, and the subscription that tells the lifecycle machine about
//! sessions appearing and ending, and the usage of a pane's end before it —
//! and the commands.

#[cfg(test)]
pub(crate) mod tests;

use crate::terminal_core::TerminalCore;
use keepdeck_fsm_runtime::request::Response;
use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::ids::{AttemptId, PermitId};
use keepdeck_lifecycle::domain::machine::{Event as LifecycleEvent, LaunchOwner};
use keepdeck_lifecycle::domain::model::{Answer, Refusal};
use keepdeck_lifecycle::infrastructure::requester::Requester as LifecycleRequester;
use keepdeck_lifecycle_api::{PaneId, SessionId};
use keepdeck_pty_sessions::domain::mode::Writer;
use keepdeck_pty_sessions::domain::screens::Screens;
use keepdeck_pty_sessions::domain::wire::{confirmed, delivered, ChoiceFault, Owed, SessionEvent, SpawnSpec, Stopped};
use keepdeck_pty_sessions::infrastructure::boundary::NotStarted;
use keepdeck_pty_sessions::infrastructure::sessions::NotDriven;
use std::collections::HashMap;
use std::sync::Arc;

/// Whose session a row is, as the lifecycle machine needs to hear it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub owner: LaunchOwner,
    pub dir: Option<Dir>,
    pub attempt: AttemptId,
}

/// The app's sessions machine: rows tagged with the lifecycle's word.
pub type SessionMachine = keepdeck_pty_sessions::infrastructure::sessions::SessionMachine<Tag>;

/// The sessions' watcher's hold on the lifecycle machine. However the watcher
/// ends — this machine gone, or a panic in it — letting go of it tells the
/// lifecycle the sessions are gone: a lifecycle that went on unaware would
/// admit launches it never hears of, and wait on their sessions for nothing.
/// The hold is the lifecycle's requester itself: asked again while a panic
/// unwinds, a lookup that could fail would abort the app. The app's exit does
/// not drop it: the process ends around it.
struct Watching {
    lifecycle: LifecycleRequester,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.lifecycle.send(LifecycleEvent::SessionsGone);
    }
}

/// Why the spawn door did not start a process.
#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    Refused(Refusal),
    /// The lifecycle machine could not be asked.
    Unavailable,
    NotStarted(NotStarted),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Refused(refusal) => write!(f, "refused: {refusal:?}"),
            OpenError::Unavailable => write!(f, "the lifecycle machine is not there"),
            // A code the page puts into words.
            OpenError::NotStarted(NotStarted::ChoiceNotCarried(_)) => write!(f, "model-choice-not-carried"),
            OpenError::NotStarted(why) => write!(f, "not started: {why:?}"),
        }
    }
}

/// Tell the lifecycle machine about every session of `sessions` appearing and
/// ending, and about the end of this watcher.
///
/// `pane_over` hears of a pane's session that is over, and whether nothing of
/// it is still to be written, once and ahead of the lifecycle: only when that
/// has heard can the pane's next process start, and by then what this one left
/// is known to be its own.
pub fn link(
    sessions: &SessionMachine,
    lifecycle: LifecycleRequester,
    pane_over: impl Fn(PaneId, bool) + Send + 'static,
    terminal_over: impl Fn(SessionId) + Send + 'static,
) {
    let mut states = sessions.machine.state();
    tauri::async_runtime::spawn(async move {
        let watching = Watching { lifecycle };
        // Presence means appeared. The first stop result revokes the
        // terminal, and only a confirmed exit releases the launch slot.
        let mut seen: HashMap<u64, Option<bool>> = HashMap::new();
        loop {
            let rows: Vec<_> = {
                let at = states.borrow_and_update();
                at.value
                    .rows
                    .iter()
                    .map(|(&id, row)| (id, row.tag.clone(), row.over().then(|| row.exit_confirmed()), row.has_written_all()))
                    .collect()
            };
            let lifecycle = &watching.lifecycle;
            for (id, tag, confirmation, written) in rows {
                let pane = tag.owner.pane();
                let reported = seen.entry(id).or_insert_with(|| {
                    lifecycle.send(LifecycleEvent::SessionAppeared {
                        session: SessionId(id),
                        attempt: Some(tag.attempt),
                        owner: tag.owner,
                        dir: tag.dir,
                    });
                    None
                });
                let Some(confirmed) = confirmation else { continue };
                if *reported == Some(confirmed) {
                    continue;
                }
                let session = SessionId(id);
                // Revoke terminal authority and close out usage once. A late
                // wait result only releases the lifecycle's launch slot.
                if reported.replace(confirmed).is_none() {
                    terminal_over(session);
                    if let Some(pane) = pane {
                        pane_over(pane, written);
                    }
                }
                lifecycle.send(if confirmed {
                    LifecycleEvent::SessionEnded { session }
                } else {
                    LifecycleEvent::SessionUnconfirmed { session }
                });
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
}

/// Own the row even while the answer is queued. Dropping the receiver
/// after a successful send must retire the exact same session too.
struct Handoff {
    sessions: SessionMachine,
    screens: Option<Arc<dyn Screens>>,
    session: Option<SessionId>,
}

impl Handoff {
    fn take(mut self) -> SessionId {
        self.session.take().expect("unclaimed session")
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        if let Some(id) = self.session {
            self.sessions.stop(id);
            if let Some(screens) = &self.screens {
                screens.release(id);
            }
        }
    }
}

pub(crate) struct Output {
    pub screens: Arc<dyn Screens>,
    pub status: crate::service_client::Deliver,
}

#[cfg(test)]
impl Output {
    pub fn screens(screens: Arc<dyn Screens>) -> Self {
        Self { screens, status: Box::new(|_| {}) }
    }
}

/// The spawn door: the lifecycle's admission first, then the PTY feature's
/// door with the attempt it admitted. A launch that did not start is told to
/// the lifecycle. Until the session ends, a Bytes session's output goes to
/// `on_event`, a Pane session's to its screen in `screens`.
pub async fn open(
    sessions: &SessionMachine,
    lifecycle: &LifecycleRequester,
    permit: PermitId,
    owner: LaunchOwner,
    spec: SpawnSpec,
    on_event: impl FnMut(SessionEvent) -> bool + Send + 'static,
    output: Output,
) -> Result<SessionId, OpenError> {
    let sessions = sessions.for_current_page();
    let lifecycle = lifecycle.clone();
    let (mut send, receive) = tokio::sync::oneshot::channel();
    // A blocking OS spawn cannot be dropped halfway through. Drive it to
    // registration or failure even if the command has been cancelled.
    tokio::spawn(async move {
        let unclaimed = (spec.mode == keepdeck_pty_sessions::domain::mode::SessionMode::Pane).then(|| output.screens.clone());
        let result = launch(&sessions, &lifecycle, (permit, owner), spec, on_event, output, send.closed()).await;
        let _ = send.send(result.map(|id| Handoff { sessions, screens: unclaimed, session: Some(id) }));
    });
    receive.await.unwrap_or(Err(OpenError::Unavailable)).map(Handoff::take)
}

async fn launch(
    sessions: &SessionMachine,
    lifecycle: &LifecycleRequester,
    (permit, owner): (PermitId, LaunchOwner),
    spec: SpawnSpec,
    on_event: impl FnMut(SessionEvent) -> bool + Send + 'static,
    output: Output,
    cancelled: impl std::future::Future<Output = ()>,
) -> Result<SessionId, OpenError> {
    let cwd = spec.cwd.as_deref().map(Dir::new);
    let response = lifecycle
        .request(|ask| LifecycleEvent::Admit {
            ask,
            permit,
            owner: owner.clone(),
            dir: cwd.clone(),
        })
        .await;
    let attempt = match response {
        Response::Replied(Answer::Admitted { attempt }) => attempt,
        Response::Replied(Answer::Refused { refusal }) => return Err(OpenError::Refused(refusal)),
        Response::Replied(_) | Response::NotSent | Response::Unanswered => {
            return Err(OpenError::Unavailable)
        }
    };
    // Execute in the directory the lifecycle compared. A remote pane's
    // local client uses it too, while the remote session claims no folder.
    let mut spec = spec;
    if owner.pane().is_some() {
        spec.cwd = cwd.as_ref().map(|dir| dir.as_str().to_owned());
    }
    let dir = if matches!(owner, LaunchOwner::Remote { .. }) { None } else { cwd };
    let opening = start_admitted(sessions, Tag { owner, dir, attempt }, spec, on_event, output);
    tokio::pin!(opening);
    let result = tokio::select! {
        biased;
        _ = cancelled => {
            // The lock spans the OS spawn. A cancellation that wins leaves
            // a tombstone. Otherwise the handoff will stop the actual id.
            let boundary = sessions.boundary.clone();
            let _ = tokio::task::spawn_blocking(move || boundary.cancel(&[attempt])).await;
            opening.await
        }
        result = &mut opening => result,
    };
    result.map_err(|why| {
        if !matches!(why, NotStarted::Unconfirmed(_) | NotStarted::AlreadyStarted) {
            lifecycle.send(LifecycleEvent::NotStarted { attempt });
        }
        OpenError::NotStarted(why)
    })
}

async fn start_admitted(
    sessions: &SessionMachine,
    tag: Tag,
    spec: SpawnSpec,
    on_event: impl FnMut(SessionEvent) -> bool + Send + 'static,
    output: Output,
) -> Result<SessionId, NotStarted> {
    let attempt = tag.attempt;
    sessions.boundary.claim(attempt)?;
    let refused = |fault: ChoiceFault| {
        log::warn!("{attempt:?} not started: it would not run on the model asked for: {fault:?}");
        NotStarted::ChoiceNotCarried(fault)
    };
    let owed = delivered(spec.model_choice.as_ref(), spec.model_delivery.as_ref()).map_err(refused)?;
    // What an adapter has to have applied: nothing, unless the plan leaves
    // the choice to it.
    let expected = match owed {
        Owed::Confirmation => spec.model_choice.clone(),
        Owed::Nothing => None,
    };
    if spec.service.as_ref().is_some_and(|service| match &tag.owner {
        LaunchOwner::Pane { .. } => false,
        LaunchOwner::Plugin { plugin, .. } => {
            plugin != &service.plugin
                || spec.mode != keepdeck_pty_sessions::domain::mode::SessionMode::Bytes
        }
        LaunchOwner::Remote { .. } => true,
    }) {
        return Err(NotStarted::Failed("the launch owner cannot use this shared service".into()));
    }
    let pane = tag.owner.pane();
    let crate::service_client::Prepared { spec, mut client, applied } = crate::service_client::prepare(sessions, attempt, pane, spec, output.status)
        .await
        .map_err(|why| sessions.check(attempt).err().unwrap_or(NotStarted::Failed(why)))?;
    confirmed(expected.as_ref(), applied.as_ref())
        .map_err(|fault| sessions.check(attempt).err().unwrap_or_else(|| refused(fault)))?;
    let activate = client.as_ref().map(|t| t.registration());
    let mut on_event = on_event;
    let deliver = move |event| {
        if matches!(event, SessionEvent::Exit { .. }) {
            client.take();
        }
        on_event(event)
    };
    let session = sessions.open(attempt, tag, pane, spec, deliver, output.screens).await?;
    if let Some(register) = activate {
        register(session);
    }
    Ok(session)
}

/// The delivery thread may retain the callback while it waits for the
/// last service to stop. Revoke before telling the page the child exited.
pub(crate) fn with_library(
    mut lease: Option<crate::mcp::connections::Lease>,
    mut send: impl FnMut(SessionEvent) -> bool,
) -> impl FnMut(SessionEvent) -> bool {
    move |event| {
        if matches!(event, SessionEvent::Exit { .. }) {
            lease.take();
        }
        let delivered = send(event);
        if !delivered {
            lease.take();
        }
        delivered
    }
}

/// The spawn door for the page. A Pane session's screen is the app's
/// terminal engine's.
#[tauri::command]
pub async fn pty_open<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    library: Option<Vec<crate::mcp::connections::Definition>>,
    spec: SpawnSpec,
    permit: PermitId,
    owner: LaunchOwner,
    on_event: tauri::ipc::Channel<SessionEvent>,
) -> Result<SessionId, String> {
    use tauri::Manager;
    let sessions = app.state::<SessionMachine>();
    let lifecycle = app.state::<crate::lifecycle::Lifecycle>();
    let core = app.state::<TerminalCore>();
    // Dropping the callback also covers failed admission and failed exec.
    let lease = match library {
        Some(entries) if !entries.is_empty() => {
            use crate::mcp::connections::{message, Failure};
            let mcp = app.state::<crate::mcp::bridge::McpBridge>();
            if !matches!(owner, LaunchOwner::Pane { .. }) {
                return Err("MCP library requires a local terminal".into());
            }
            Some(mcp.connections.attach(
                spec.held_secret().ok_or("Missing MCP identity")?.expose(),
                spec.cwd.as_deref().ok_or_else(|| message(Failure::Directory))?,
                entries,
            ).map_err(message)?)
        }
        _ => None,
    };
    let events = app.clone();
    open(
        &sessions,
        &lifecycle.requester(),
        permit,
        owner,
        spec,
        with_library(lease, move |event| on_event.send(event).is_ok()),
        Output {
            screens: Arc::new(core.inner().clone()),
            status: Box::new(move |report| {
                use tauri::Emitter;
                let _ = events.emit(crate::bridge::AGENT_STATUS_EVENT, &report);
            }),
        },
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pty_service_preparation(
    sessions: tauri::State<'_, SessionMachine>,
    plugin: String,
    handoff: String,
    begin: bool,
) -> Result<(), String> {
    sessions.service_preparation(plugin, handoff, begin).await
}

#[tauri::command(async)]
pub fn pty_write(
    sessions: tauri::State<'_, SessionMachine>,
    id: SessionId,
    data: Vec<u8>,
) -> Result<(), NotDriven> {
    sessions.write(id, &data, Writer::Page)
}

#[tauri::command]
pub fn pty_resize(
    sessions: tauri::State<'_, SessionMachine>,
    id: SessionId,
    cols: u16,
    rows: u16,
) -> Result<(), NotDriven> {
    sessions.resize(id, cols, rows, Writer::Page)
}

/// Stop this exact session; answers once it is over.
#[tauri::command]
pub async fn pty_stop(
    sessions: tauri::State<'_, SessionMachine>,
    id: SessionId,
) -> Result<Stopped, String> {
    Ok(sessions.stop_and_wait(id).await)
}
