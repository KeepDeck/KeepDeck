//! All children here are fixtures. The HTTP address is just a JSON string.
//! The only socket is a fixture's listener inside the adapter's own directory.

use super::*;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::Path;

fn json() -> Readiness {
    Readiness::JsonLine {
        field: "location".into(),
        password_env: "FIXTURE_PASSWORD".into(),
    }
}

fn socket() -> Readiness {
    Readiness::UnixSocket {
        prefix: "unix://".into(),
    }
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
