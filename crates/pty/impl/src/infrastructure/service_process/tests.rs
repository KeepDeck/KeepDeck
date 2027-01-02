//! All children are fixtures. Only private sockets and local ephemeral ports.

use super::*;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;

fn json() -> Readiness {
    serde_json::from_str(
        r#"{"kind":"jsonLine","field":"location","passwordEnv":"FIXTURE_PASSWORD"}"#,
    )
    .unwrap()
}

fn socket() -> Readiness {
    serde_json::from_str(r#"{"kind":"unixSocket","prefix":"unix://"}"#).unwrap()
}

fn fixture(dir: &TempDir, script: &str, ready: &Readiness) -> Result<ServiceProcess, String> {
    ServiceProcess::start(
        "sh",
        &["-c".into(), script.into(), "fixture".into()],
        &[
            ("FIXTURE_OPTION".into(), "explicit".into()),
            ("KEEPDECK_BRIDGE".into(), "synthetic".into()),
        ],
        dir.path().to_str().unwrap(),
        ready,
        &|| false,
    )
}

#[test]
fn each_launch_has_its_own_password_and_keeps_stdin_open_until_drop() {
    let dir = tempfile::tempdir().unwrap();
    let mut previous = None;
    for _ in 0..2 {
        let mut service = fixture(
            &dir,
            r#"
            test "$FIXTURE_OPTION" = explicit || exit 1
            test -z "$KEEPDECK_BRIDGE$CARGO_PKG_NAME" || exit 2
            echo '{"location":"http://127.0.0.1:4567"}'
            read -r expected || exit 3
            test "$expected" = "$FIXTURE_PASSWORD" || exit 4
            # A full stdout pipe must not keep this process from seeing EOF.
            /usr/bin/perl -e 'print "x" x 1048576'
            touch drained
            read -r extra || echo done > eof
        "#,
            &json(),
        )
        .unwrap();
        assert_eq!(service.endpoint(), "http://127.0.0.1:4567");
        let (key, value) = service.client_env().unwrap();
        assert_eq!(key, "FIXTURE_PASSWORD");
        let id = Uuid::parse_str(value).unwrap();
        assert_eq!(id.get_version_num(), 4);
        assert!(previous != Some(id));
        previous = Some(id);
        assert!(service.alive());
        writeln!(service.child.stdin.as_mut().unwrap(), "{id}").unwrap();
        // The large write may take longer than the shutdown grace on a
        // busy machine. Start that clock once the fixture is waiting for EOF.
        let drained = dir.path().join("drained");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !drained.exists() {
            assert!(service.alive() && Instant::now() < deadline);
            thread::sleep(POLL);
        }
        fs::remove_file(drained).unwrap();
        drop(service);
        assert_eq!(
            fs::read_to_string(dir.path().join("eof")).unwrap(),
            "done\n"
        );
        fs::remove_file(dir.path().join("eof")).unwrap();
    }
}

#[test]
fn only_a_canonical_ipv4_loopback_http_address_with_a_port_is_ready() {
    for invalid in [
        "https://127.0.0.1:80",
        "http://localhost:80",
        "http://0.0.0.0:80",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:+1",
        "http://127.0.0.1:80/path",
        "http://127.0.0.1:80?x",
    ] {
        let line = serde_json::json!({"location":invalid}).to_string();
        assert!(
            loopback_endpoint(line.as_bytes(), "location").is_err(),
            "{invalid}"
        );
    }
    for line in ["{}", "null", r#"{"location":1}"#, "garbage"] {
        assert!(loopback_endpoint(line.as_bytes(), "location").is_err());
    }
}

#[test]
fn tcp_probe_requires_a_listener_on_the_announced_port() {
    use socket2::{Domain, Socket, Type};
    let dir = tempfile::tempdir().unwrap();
    let ready: Readiness = serde_json::from_str(
        r#"{"kind":"jsonLine","field":"location","passwordEnv":"SECRET","probe":"tcp"}"#,
    )
    .unwrap();
    // Reserve the port without listening. The same announcement only
    // becomes ready once this fixture actually accepts connections.
    let listener = Socket::new(Domain::IPV4, Type::STREAM, None).unwrap();
    listener
        .bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())
        .unwrap();
    let address = listener.local_addr().unwrap().as_socket().unwrap();
    let script = format!(r#"echo '{{"location":"http://{address}"}}'; read -r line"#);
    let command = service_command(
        "/bin/sh",
        &["-c".into(), script.clone()],
        &[],
        dir.path().to_str().unwrap(),
    );
    let err = ServiceProcess::launch(command, &ready, Duration::from_millis(150), &|| false)
        .err()
        .unwrap();
    assert!(err.contains("timed out"), "{err}");
    listener.listen(1).unwrap();
    let service = fixture(&dir, &script, &ready).unwrap();
    assert_eq!(service.endpoint(), format!("http://{address}"));
    listener.set_nonblocking(true).unwrap();
    let mut client = accept_soon(&listener);
    client.set_nonblocking(false).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert_eq!(client.read(&mut [0]).unwrap(), 0, "probe must send no data");
}

/// The connection a client has just opened to `listener`. The client's
/// `connect()` returns once its own side of the handshake is done; the
/// connection reaches the listener's queue a moment later (microseconds on
/// macOS loopback, longer under load). One non-blocking `accept()` would race
/// it, so wait, within a bound.
fn accept_soon(listener: &socket2::Socket) -> socket2::Socket {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match listener.accept() {
            Ok((client, _)) => return client,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    Instant::now() < deadline,
                    "the probe's connection never reached the listener"
                );
                thread::sleep(POLL);
            }
            Err(error) => panic!("accept on the probe's listener: {error}"),
        }
    }
}

fn project_probe() -> WebSocketProbe {
    WebSocketProbe {
        method: "hello".into(),
        params: r#"{"version":2}"#.into(),
        result_field: "version".into(),
        then: "ack".into(),
    }
}

#[test]
fn socket_probe_only_acknowledges_a_matching_successful_reply() {
    use serde_json::{json, Value};
    use std::os::unix::net::UnixStream;
    use tungstenite::Message;

    let valid = json!({"id":1, "result":{"version":"2"}});
    for reply in [
        Message::text(valid.to_string()),
        Message::text(r#"{"id":2,"result":{"version":"2"}}"#),
        Message::text(r#"{"id":1,"error":"private","result":{"version":"2"}}"#),
        Message::text(r#"{"id":1,"result":{}}"#),
        Message::text(r#"{"id":1,"result":{"version":""}}"#),
        Message::text("private invalid JSON"),
        Message::binary(valid.to_string().into_bytes()),
        Message::text(json!({"id":1,"result":{"version":"x".repeat(LINE_LIMIT)}}).to_string()),
    ] {
        let success = reply == Message::text(valid.to_string());
        let (client, server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let worker = thread::spawn(move || websocket_probe(&client, &project_probe()));
        let mut project = tungstenite::accept(server).unwrap();
        let request = project.read().unwrap().into_text().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&request).unwrap(),
            json!({"id":1,"method":"hello","params":{"version":2}})
        );
        // An oversized frame can be rejected as soon as its header arrives.
        let oversized = reply.len() > LINE_LIMIT;
        if let Err(error) = project.send(reply) {
            assert!(oversized, "{error}");
        }
        let outcome = worker.join().unwrap();
        if success {
            outcome.unwrap();
            assert_eq!(project.read().unwrap(), Message::text(r#"{"method":"ack"}"#));
        } else {
            assert!(!outcome.unwrap_err().contains("private"));
            assert!(project.read().is_err());
        }
    }
}

#[test]
fn malformed_or_oversized_probe_settings_fail_before_upgrade() {
    let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    for params in [
        "private invalid JSON".to_owned(),
        "x".repeat(LINE_LIMIT + 1),
        format!(r#""{}""#, "x".repeat(LINE_LIMIT - 2)),
    ] {
        let probe = WebSocketProbe {
            params,
            ..project_probe()
        };
        let error = websocket_probe(&client, &probe).unwrap_err();
        assert!(!error.contains("private"));
    }
    drop(client);
    assert_eq!(server.read(&mut [0]).unwrap(), 0);
}

#[test]
fn stalled_upgrade_obeys_deadline_and_cancellation_and_removes_socket() {
    let ready = Readiness::UnixSocket {
        prefix: "unix://".into(),
        probe: Some(project_probe()),
    };
    for cancel in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let script = r#"
            use IO::Socket::UNIX;
            my $path = shift;
            $path =~ s{^unix://}{};
            my $listener = IO::Socket::UNIX->new(Local => $path, Listen => 1) or die;
            my $peer = $listener->accept() or die;
            open my $f, ">", "address" or die;
            print $f $path;
            close $f;
            <STDIN>;
        "#;
        let command = service_command(
            "/usr/bin/perl",
            &["-e".into(), script.into()],
            &[],
            dir.path().to_str().unwrap(),
        );
        let address = dir.path().join("address");
        let wait = if cancel {
            START_WAIT
        } else {
            Duration::from_millis(500)
        };
        let start = Instant::now();
        let error = ServiceProcess::launch(command, &ready, wait, &|| cancel && address.exists())
            .err()
            .unwrap();
        assert!(
            error.contains(if cancel { "cancelled" } else { "timed out" }),
            "{error}"
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        let path = fs::read_to_string(address).unwrap();
        assert!(!Path::new(&path).parent().unwrap().exists());
    }
}

#[test]
fn malformed_or_oversized_first_record_fails_without_exposing_stdout() {
    let dir = tempfile::tempdir().unwrap();
    for (script, reason) in [
        (
            r#"echo private-fixture; echo '{"location":"http://127.0.0.1:80"}'; read -r x"#,
            "JSON",
        ),
        (
            r#"/usr/bin/perl -e 'print "x" x 65536'; read -r x"#,
            "too long",
        ),
        ("exec 1>&-; read -r x", "closed stdout"),
    ] {
        let error = fixture(&dir, script, &json()).err().unwrap();
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("private-fixture"));
    }
}

#[test]
fn socket_argument_is_last_private_and_removed_with_the_service() {
    let dir = tempfile::tempdir().unwrap();
    let mut service = ServiceProcess::start(
        "/usr/bin/perl",
        &[
            "-e".into(),
            r#"
            use IO::Socket::UNIX;
            die unless shift eq "sentinel" && @ARGV == 1;
            my $path = shift;
            die unless $path =~ s{^unix://}{};
            my $listener = IO::Socket::UNIX->new(Local => $path, Listen => 1) or die;
            <STDIN>;
        "#
            .into(),
            "sentinel".into(),
        ],
        &[],
        dir.path().to_str().unwrap(),
        &socket(),
        &|| false,
    )
    .unwrap();
    assert!(service.alive());
    assert!(service.client_env().is_none());
    let path = Path::new(service.endpoint().strip_prefix("unix://").unwrap()).to_owned();
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_socket());
    let private = path.parent().unwrap();
    assert_eq!(
        private.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    drop(service);
    assert!(!private.exists());
}

#[test]
fn a_regular_file_is_not_a_socket_and_failed_start_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let script = r#"path=${1#unix://}; echo "$path" > address; : > "$path"; read -r x"#;
    let err = fixture(&dir, script, &socket()).err().unwrap();
    assert!(err.contains("not a Unix socket"));
    let path = fs::read_to_string(dir.path().join("address")).unwrap();
    assert!(!Path::new(path.trim()).parent().unwrap().exists());
}

#[test]
fn exit_before_readiness_is_reported_for_both_handshakes() {
    let dir = tempfile::tempdir().unwrap();
    for ready in [json(), socket()] {
        let err = fixture(&dir, "exit 7", &ready).err().unwrap();
        assert!(
            err.contains("exited") || err.contains("closed stdout"),
            "{err}"
        );
    }
}

#[test]
fn both_handshakes_time_out_even_with_an_unfinished_line() {
    let dir = tempfile::tempdir().unwrap();
    for ready in [json(), socket()] {
        let command = service_command(
            "/bin/sh",
            &["-c".into(), "printf partial; read -r x".into()],
            &[],
            dir.path().to_str().unwrap(),
        );
        let err = ServiceProcess::launch(command, &ready, Duration::from_millis(100), &|| false)
            .err()
            .unwrap();
        assert!(err.contains("timed out"), "{err}");
    }
}

#[test]
fn service_keeps_the_hosts_xdg_directories() {
    let dir = tempfile::tempdir().unwrap();
    let command = service_command("/bin/sh", &[], &[], dir.path().to_str().unwrap());
    for key in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        let value = command
            .get_envs()
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| value);
        assert_eq!(value, std::env::var_os(key).as_deref(), "{key}");
    }
}

#[test]
fn a_cancelled_start_never_attempts_to_spawn() {
    let dir = tempfile::tempdir().unwrap();
    let error = ServiceProcess::start(
        "./no-such-fixture",
        &[],
        &[],
        dir.path().to_str().unwrap(),
        &json(),
        &|| true,
    )
    .err()
    .unwrap();
    assert_eq!(error, "service startup cancelled");
}

#[test]
fn cancellation_interrupts_both_stalled_handshakes_and_cleans_up() {
    for ready in [json(), socket()] {
        let dir = tempfile::tempdir().unwrap();
        let waiting = dir.path().join("waiting");
        // Signal cancellation only after the fixture starts. Neither the
        // unfinished line nor the absent socket can complete the handshake.
        let script = r#"
            trap 'echo stopped > eof; exit 0' TERM
            printf partial
            echo "${1#unix://}" > address
            : > waiting
            read -r line || echo stopped > eof
        "#;
        let started = Instant::now();
        let error = ServiceProcess::start(
            "/bin/sh",
            &["-c".into(), script.into(), "fixture".into()],
            &[],
            dir.path().to_str().unwrap(),
            &ready,
            &|| waiting.exists(),
        )
        .err()
        .unwrap();
        assert_eq!(error, "service startup cancelled");
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(dir.path().join("eof").is_file());
        if matches!(ready, Readiness::UnixSocket { .. }) {
            let address = fs::read_to_string(dir.path().join("address")).unwrap();
            assert!(!Path::new(address.trim()).parent().unwrap().exists());
        }
    }
}

#[test]
fn drop_bounds_the_wait_for_a_stubborn_process_and_reaps_it() {
    let dir = tempfile::tempdir().unwrap();
    let service = fixture(
        &dir,
        r#"
        echo '{"location":"http://127.0.0.1:1"}'
        exec /bin/sleep 30
    "#,
        &json(),
    )
    .unwrap();
    let pid = service.child.id();
    let start = Instant::now();
    drop(service);
    assert!(start.elapsed() < Duration::from_secs(3));
    // SAFETY: ask only about this test's own child. No status buffer.
    assert_eq!(
        unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), libc::WNOHANG) },
        -1
    );
    assert_eq!(
        io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
}

#[test]
fn an_exited_leader_is_not_alive_and_drop_stops_its_remaining_group() {
    let dir = tempfile::tempdir().unwrap();
    // Only the worker reports readiness, once its TERM handler is in place.
    let mut service = fixture(
        &dir,
        r#"
        exec /usr/bin/perl -e '
            my $worker = fork();
            die unless defined $worker;
            if ($worker) { <STDIN>; exit 0 }
            $SIG{TERM} = sub { open my $f, ">", "stopped" or die; close $f; exit 0 };
            $| = 1;
            print qq({"location":"http://127.0.0.1:1"}\n);
            sleep 30;
        '
    "#,
        &json(),
    )
    .unwrap();
    drop(service.child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(2);
    while service.alive() && Instant::now() < deadline {
        thread::sleep(POLL);
    }
    assert!(!service.alive());
    drop(service);
    assert!(dir.path().join("stopped").is_file());
}

#[test]
fn a_link_to_a_private_socket_is_ready_and_the_service_removes_it_on_term() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let service = fixture(
        &dir,
        r#"
        exec /usr/bin/perl -MIO::Socket::UNIX -e '
            $SIG{TERM}=sub { unlink "actual"; exit 0 };
            my $listener = IO::Socket::UNIX->new(Local => "actual", Listen => 1) or die;
            chmod 0600, "actual";
            symlink "$ENV{PWD}/actual", $ARGV[0] or die;
            sleep 30
        ' "${1#unix://}"
    "#,
        &socket(),
    )
    .unwrap();
    let address = service.endpoint().strip_prefix("unix://").unwrap();
    assert!(Path::new(address).is_symlink());
    fs::set_permissions(dir.path().join("actual"), fs::Permissions::from_mode(0o666)).unwrap();
    assert!(socket_ready(address).is_err());
    drop(service);
    assert!(!dir.path().join("actual").exists());
}
