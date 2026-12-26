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
use keepdeck_pty_sessions::domain::wire::{SessionEvent, SpawnSpec, Stopped};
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
        let mut seen: HashMap<u64, bool> = HashMap::new();
        loop {
            let rows: Vec<(u64, Tag, Option<bool>)> = {
                let at = states.borrow_and_update();
                at.value
                    .rows
                    .iter()
                    .map(|(&id, row)| (id, row.tag.clone(), row.over().then(|| row.has_written_all())))
                    .collect()
            };
            let lifecycle = &watching.lifecycle;
            for (id, tag, over) in rows {
                let pane = tag.owner.pane();
                let ended = seen.entry(id).or_insert_with(|| {
                    lifecycle.send(LifecycleEvent::SessionAppeared {
                        session: SessionId(id),
                        attempt: Some(tag.attempt),
                        owner: tag.owner,
                        dir: tag.dir,
                    });
                    false
                });
                if let (Some(written), false) = (over, *ended) {
                    *ended = true;
                    terminal_over(SessionId(id));
                    if let Some(pane) = pane {
                        pane_over(pane, written);
                    }
                    lifecycle.send(LifecycleEvent::SessionEnded {
                        session: SessionId(id),
                    });
                }
            }
            if states.changed().await.is_err() {
                return;
            }
        }
    });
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
    screens: Arc<dyn Screens>,
) -> Result<SessionId, OpenError> {
    let sessions = sessions.for_current_page();
    let lifecycle = lifecycle.clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    // Dropping the command future cannot cancel a blocking OS spawn.
    // Own the entire admission through registration, including the answer
    // to the lifecycle. If the receiver went away, retire that exact row.
    tokio::spawn(async move {
        let result = launch(&sessions, &lifecycle, permit, owner, spec, on_event, screens).await;
        if let Err(Ok(id)) = send.send(result) {
            sessions.stop(id);
        }
    });
    receive.await.unwrap_or(Err(OpenError::Unavailable))
}

async fn launch(
    sessions: &SessionMachine,
    lifecycle: &LifecycleRequester,
    permit: PermitId,
    owner: LaunchOwner,
    spec: SpawnSpec,
    on_event: impl FnMut(SessionEvent) -> bool + Send + 'static,
    screens: Arc<dyn Screens>,
) -> Result<SessionId, OpenError> {
    let dir = match owner {
        LaunchOwner::Remote { .. } => None,
        _ => spec.cwd.as_deref().map(Dir::new),
    };
    let response = lifecycle
        .request(|ask| LifecycleEvent::Admit {
            ask,
            permit,
            owner: owner.clone(),
            dir: dir.clone(),
        })
        .await;
    let attempt = match response {
        Response::Replied(Answer::Admitted { attempt }) => attempt,
        Response::Replied(Answer::Refused { refusal }) => return Err(OpenError::Refused(refusal)),
        Response::Replied(_) | Response::NotSent | Response::Unanswered => {
            return Err(OpenError::Unavailable)
        }
    };
    if spec.service.as_ref().is_some_and(|service| match &owner {
        LaunchOwner::Pane { .. } => false,
        LaunchOwner::Plugin { plugin, .. } => {
            plugin != &service.plugin
                || spec.mode != keepdeck_pty_sessions::domain::mode::SessionMode::Bytes
        }
        LaunchOwner::Remote { .. } => true,
    }) {
        lifecycle.send(LifecycleEvent::NotStarted { attempt });
        return Err(OpenError::NotStarted(NotStarted::Failed(
            "the launch owner cannot use this shared service".into(),
        )));
    }
    let pane = owner.pane();
    let (spec, on_event, activate) = {
        let (spec, mut client) = crate::service_client::prepare(sessions, pane, spec)
            .await
            .map_err(|why| {
                lifecycle.send(LifecycleEvent::NotStarted { attempt });
                OpenError::NotStarted(NotStarted::Failed(why))
            })?;
        let activate = client.as_ref().map(|t| t.registration());
        let mut on_event = on_event;
        let deliver = move |event| {
            if matches!(event, SessionEvent::Exit { .. }) {
                client.take();
            }
            on_event(event)
        };
        (spec, deliver, activate)
    };
    match sessions
        .open(
            attempt,
            Tag {
                owner,
                dir,
                attempt,
            },
            pane,
            spec,
            on_event,
            screens,
        )
        .await
    {
        Ok(session) => {
            if let Some(register) = activate {
                register(session);
            }
            Ok(session)
        }
        Err(why) => {
            lifecycle.send(LifecycleEvent::NotStarted { attempt });
            Err(OpenError::NotStarted(why))
        }
    }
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
    open(
        &sessions,
        &lifecycle.requester(),
        permit,
        owner,
        spec,
        with_library(lease, move |event| on_event.send(event).is_ok()),
        Arc::new(core.inner().clone()),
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
