//! A real pane and a background limits request sharing one local service.
use super::*;
use crate::session_machine::Tag;
use keepdeck_lifecycle::domain::machine::LaunchOwner;
use keepdeck_lifecycle_api::{AttemptId, PaneId, SessionId};
use keepdeck_pty_sessions::domain::{
    mode::SessionMode,
    screens::{NoScreen, Screens},
    wire::{Readiness, SpawnSecrets, SpawnSpec, Stopped, WebSocketProbe},
};
use keepdeck_pty_sessions::domain::sessions::STOP_GRACE;
use std::fs;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use tauri::Manager;
use tokio::time::{sleep, timeout};
use tungstenite::{Message, WebSocket};

const PLUGIN: &str = "fixture";
const METHOD: &str = "account/rateLimits/read";
const POLL: Duration = Duration::from_millis(10);

fn read(socket: &mut WebSocket<UnixStream>) -> Value {
    serde_json::from_str(socket.read().unwrap().to_text().unwrap()).unwrap()
}

// The pool launches the test executable in a private directory. Its first
// connection is the readiness probe, the second is the actual limits RPC.
#[test]
#[ignore = "subprocess fixture for the managed RPC tests"]
fn held_service() {
    let Ok(dir) = std::env::var("RPC_TEST_DIR") else {
        return;
    };
    // Bound the fixture's lifetime even if the parent test itself crashes.
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(30));
        std::process::exit(1);
    });
    let root = Path::new(&dir);
    let address = std::env::args().next_back().unwrap();
    let listener = UnixListener::bind(address.strip_prefix("ws+unix://").unwrap()).unwrap();
    let pid = std::process::id();
    fs::write(root.join("pid"), pid.to_string()).unwrap();
    let initialize = || {
        let mut socket = tungstenite::accept(listener.accept().unwrap().0).unwrap();
        assert_eq!(read(&mut socket)["method"], "initialize");
        socket
            .send(Message::text(
                json!({"id":1,"result":{"userAgent":"local"}}).to_string(),
            ))
            .unwrap();
        assert_eq!(read(&mut socket)["method"], "initialized");
        socket
    };
    drop(initialize());
    let mut socket = initialize();
    assert_eq!(read(&mut socket), json!({"method":METHOD,"id":2}));
    fs::write(root.join("held"), []).unwrap();
    while !root.join("reply").exists() {
        thread::sleep(POLL);
    }
    socket
        .send(Message::text(
            json!({"id":2,"result":{"pid":pid}}).to_string(),
        ))
        .unwrap();
    // Neither a client disconnect nor a successful reply ends this process.
    // Only the pool's final release should stop it.
    thread::park();
}

/// A screen for every session, with nobody at it.
pub(crate) struct AnyScreen;
impl Screens for AnyScreen {
    fn open(&self, _: SessionId, _: u16, _: u16) -> Result<(), NoScreen> {
        Ok(())
    }
    fn output(&self, _: SessionId, _: Vec<u8>) {}
    fn exited(&self, _: SessionId) {}
}

fn plan(root: &Path) -> SharedService {
    SharedService {
        plugin: PLUGIN.into(),
        key: "local".into(),
        // The command door takes a name, never a path: the shell becomes the
        // test executable, under the same pid.
        command: "sh".into(),
        // The service appends its endpoint. The harness treats it as a
        // second exact filter, which matches no test name.
        args: vec![
            "-c".into(),
            r#"exec "$0" "$@""#.into(),
            std::env::current_exe().unwrap().to_str().unwrap().into(),
            "--ignored".into(),
            "--exact".into(),
            "rpc_child::managed_tests::held_service".into(),
        ],
        env: vec![("RPC_TEST_DIR".into(), root.to_str().unwrap().into())],
        inherit_env: None,
        ready: Readiness::UnixSocket {
            prefix: "ws+unix://".into(),
            probe: Some(WebSocketProbe {
                method: "initialize".into(),
                params: "{}".into(),
                result_field: "userAgent".into(),
                then: "initialized".into(),
            }),
        },
        client_flag: "--remote".into(),
        client_arg_index: Some(2),
        client_config: None,
        channel_env: None,
        handoff: None,
        client_endpoint: None,
    }
}

async fn pane(sessions: &SessionMachine, plan: &SharedService, root: &Path) -> SessionId {
    let pane = PaneId(1);
    let attempt = AttemptId(1);
    let tag = Tag {
        owner: LaunchOwner::Pane { pane },
        dir: None,
        attempt,
    };
    let spec = SpawnSpec {
        service: Some(plan.clone()),
        command: Some("/bin/sh".into()),
        args: vec!["-c".into(), "exec /bin/cat".into()],
        env: vec![],
        env_defaults: vec![],
        cwd: Some(root.to_str().unwrap().into()),
        cols: 80,
        rows: 24,
        secrets: SpawnSecrets {
            mcp: Some("pane-mcp".into()),
            bridge: Some("pane-bridge".into()),
        },
        mode: SessionMode::Pane,
    };
    sessions
        .open(attempt, tag, Some(pane), spec, |_| true, Arc::new(AnyScreen))
        .await
        .unwrap()
}

#[derive(Debug)]
enum End {
    Reply,
    Cancel,
    Stop,
    Timeout,
}

async fn last_pane(end: End) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let plan = plan(root);
    let sessions = SessionMachine::start(STOP_GRACE);
    let pane = pane(&sessions, &plan, root).await;
    let pid: libc::pid_t = fs::read_to_string(root.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    let server = RpcServerSpec {
        id: "local".into(),
        command: plan.command.clone(),
        args: plan.args.clone(),
        handshake: Some(Handshake {
            method: "initialize".into(),
            params: Some(json!({})),
            then: Some("initialized".into()),
        }),
        methods: vec![METHOD.into()],
    };
    let app = tauri::test::mock_app();
    app.manage(RpcChildPool::default());
    app.manage(sessions.clone());
    let limit = Duration::from_secs(2);
    let started = Instant::now();
    let client = app.handle().clone();
    let request = if matches!(end, End::Timeout) {
        // Below the command, whose own limit is longer than a test should be.
        tokio::spawn(async move {
            managed_request(&client.state(), plan, server, METHOD.into(), None, limit).await
        })
    } else {
        tokio::spawn(async move {
            plugin_rpc_request(
                client.state(),
                client.state(),
                Some(plan),
                PLUGIN.into(),
                server,
                METHOD.into(),
                None,
            )
            .await
        })
    };
    timeout(Duration::from_secs(5), async {
        while !root.join("held").exists() {
            assert!(
                !request.is_finished(),
                "RPC completed before reaching service"
            );
            sleep(POLL).await;
        }
    })
    .await
    .expect("limits request reached service");
    assert_eq!(sessions.stop_and_wait(pane).await, Stopped::Exited);
    assert!(!request.is_finished());
    assert!(super::tests::exists(pid));
    let closed = Instant::now();
    match end {
        End::Reply => {
            // Another plugin's stop is not this one's.
            plugin_rpc_stop(app.state(), "other".into()).await.unwrap();
            fs::write(root.join("reply"), []).unwrap();
            let answer = request.await.unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&answer.result).unwrap(),
                json!({"pid":pid})
            );
        }
        End::Cancel => {
            request.abort();
            assert!(request.await.unwrap_err().is_cancelled());
        }
        End::Stop => {
            plugin_rpc_stop(app.state(), PLUGIN.into()).await.unwrap();
            // Well inside the request's own limit, and with no reply sent.
            let error = timeout(Duration::from_secs(2), request)
                .await
                .expect("the stop ends the held request")
                .unwrap()
                .unwrap_err();
            assert!(error.contains("plugin stopped"), "{error}");
        }
        End::Timeout => {
            let error = timeout(limit + Duration::from_secs(1), request)
                .await
                .unwrap()
                .unwrap()
                .unwrap_err();
            assert!(error.contains("timed out"), "{error}");
            assert!(started.elapsed() >= limit, "premature timeout");
        }
    }
    timeout(Duration::from_secs(2), async {
        while super::tests::exists(pid) {
            sleep(POLL).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("service {pid} survived {end:?}"));
    eprintln!(
        "{end:?}: service {pid} reaped {:?} after pane exit",
        closed.elapsed()
    );
}

#[tokio::test]
async fn last_pane_closes_before_the_limits_reply() {
    last_pane(End::Reply).await;
}

#[tokio::test]
async fn cancelling_held_limits_releases_the_last_lease() {
    last_pane(End::Cancel).await;
}

#[tokio::test]
async fn stopping_the_plugin_cancels_held_limits_and_releases_the_last_lease() {
    last_pane(End::Stop).await;
}

#[test]
fn a_stop_cancels_only_what_its_plugin_asked_before_it() {
    let pool = RpcChildPool::default();
    let before = pool.until_stopped(PLUGIN);
    let other = pool.until_stopped("other");
    pool.stop(PLUGIN);
    let after = pool.until_stopped(PLUGIN);
    assert!(before.has_changed().is_err(), "cancelled");
    assert!(other.has_changed().is_ok(), "another plugin's goes on");
    assert!(after.has_changed().is_ok(), "enabled again, it asks afresh");
}

#[tokio::test]
async fn limits_timeout_releases_the_last_lease() {
    last_pane(End::Timeout).await;
}
