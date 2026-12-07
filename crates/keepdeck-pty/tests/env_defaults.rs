//! `env_defaults` semantics in ISOLATION: `std::env::set_var` mutates the
//! process-global environ, which races `posix_spawn`/`env::vars()` in other
//! threads — so this lives in its own test binary (own process, one test)
//! instead of the parallel pty_session suite.

use std::time::Duration;

use keepdeck_pty::{PtySession, PtySpec, TermSize};

mod support;
use support::{read, Seen};

#[test]
fn env_defaults_yield_to_the_inherited_environment() {
    // A key the environment already carries must survive a default; a key
    // it lacks must receive one.
    std::env::set_var("KD_PTY_TEST_PRESET", "user-value");
    let mut spec = PtySpec {
        command: "/bin/sh".to_string(),
        args: vec![
            "-c".to_string(),
            "echo ${KD_PTY_TEST_PRESET}:${KD_PTY_TEST_FRESH}".to_string(),
        ],
        env: Vec::new(),
        env_defaults: vec![
            ("KD_PTY_TEST_PRESET".into(), "default-loses".into()),
            ("KD_PTY_TEST_FRESH".into(), "default-wins".into()),
        ],
        cwd: None,
        size: TermSize::default(),
    };
    spec.env.push(("KD_PTY_TEST_NOISE".into(), "x".into()));
    let (_session, output) = PtySession::spawn(spec).expect("spawn sh");
    let rx = read(output);
    let mut out = Vec::new();
    while let Ok(seen) = rx.recv_timeout(Duration::from_secs(5)) {
        match seen {
            Seen::Output(bytes) => out.extend_from_slice(&bytes),
            Seen::Exited(exit) => {
                assert!(exit.success, "{exit:?}");
                break;
            }
        }
    }
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("user-value:default-wins"), "got: {text}");
}
