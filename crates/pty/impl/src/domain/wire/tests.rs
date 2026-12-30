//! The spawn request as the page writes it, and the rules that read it.

use super::*;

/// A spec as the page writes it, with `secret` as given.
fn spec_with(secret: &str) -> SpawnSpec {
    serde_json::from_str(&format!(
        r#"{{"command": null, "cwd": null, "cols": 1, "rows": 1{secret}}}"#
    ))
    .expect("the page's spec reads")
}

#[test]
fn a_native_client_requires_the_panes_secret_and_no_handoff() {
    let service = |handoff: &str| {
        format!(
            r#", "service": {{"plugin": "sample", "key": "v1", "command": "server",
                "args": [], "env": [], "clientFlag": "--server"{handoff},
                "ready": {{"kind":"jsonLine","field":"url","passwordEnv":"PASSWORD"}}}}"#
        )
    };
    let named = r#", "secret": "s""#;
    assert!(spec_with(&(service("") + named)).admits_client());
    assert!(!spec_with(&(service(r#", "handoff": "operation""#) + named)).admits_client());
    for none in ["", r#", "secret": """#] {
        assert!(!spec_with(&(service("") + none)).admits_client(), "{none}");
    }
}

fn choice(id: &str, effort: Option<&str>) -> ModelChoice {
    ModelChoice { id: id.into(), effort: effort.map(Into::into) }
}

#[test]
fn a_plan_carries_only_the_choice_that_was_asked_for() {
    use ChoiceFault::{Different, Missing, Unasked};
    let (plain, high) = (Some(choice("a", None)), Some(choice("a", Some("high"))));
    let table = [
        (None, None, Ok(())),
        (plain.clone(), plain.clone(), Ok(())),
        (high.clone(), high.clone(), Ok(())),
        (plain.clone(), None, Err(Missing)),
        (None, plain.clone(), Err(Unasked)),
        (plain.clone(), Some(choice("b", None)), Err(Different)),
        (high.clone(), Some(choice("a", Some("low"))), Err(Different)),
        (high.clone(), plain.clone(), Err(Different)),
        (plain, high, Err(Different)),
    ];
    for (wanted, held, answer) in table {
        assert_eq!(confirmed(wanted.as_ref(), held.as_ref()), answer, "{wanted:?} {held:?}");
        // A plan is read by the same rule, and an adapter's promise owes more.
        for (via, owed) in [(Via::Process, Owed::Nothing), (Via::Native, Owed::Confirmation)] {
            let said = held.clone().map(|choice| ModelDelivery { choice, via });
            let owed = if said.is_some() { owed } else { Owed::Nothing };
            assert_eq!(delivered(wanted.as_ref(), said.as_ref()), answer.map(|()| owed), "{wanted:?} {said:?}");
        }
    }
}

/// The webview sends camelCase keys; the FIELD names are raw serde (no
/// Tauri conversion) — this pins the wire shape end to end, especially
/// the multi-word `envDefaults`. The sending side's wrapper must pin the
/// same shape — change both together.
#[test]
fn spawn_spec_deserializes_the_webviews_camel_case_wire() {
    let spec: SpawnSpec = serde_json::from_str(
        r#"{
            "command": "opencode",
            "args": ["-s", "x"],
            "service": {
                "plugin": "sample", "workspace": "ws", "team": "one", "key": "v1",
                "command": "server", "args": [], "env": [],
                "ready": {"kind":"jsonLine","field":"url","passwordEnv":"PASSWORD"},
                "clientFlag": "--server"
            },
            "env": [["A", "1"]],
            "envDefaults": [["OPENCODE_CONFIG_DIR", "/kd/opencode/ws-1"]],
            "cwd": "/repo",
            "cols": 80,
            "rows": 24,
            "secret": "s-pane",
            "modelChoice": {"id": "asked", "effort": "high"},
            "modelDelivery": {"choice": {"id": "said"}, "via": "native"}
        }"#,
    )
    .unwrap();
    let service = spec.service.unwrap();
    assert_eq!(service.client_flag, "--server");
    assert!(
        matches!(service.ready, Readiness::JsonLine {password_env, ..} if password_env == "PASSWORD")
    );
    assert_eq!(
        spec.env_defaults,
        vec![(
            "OPENCODE_CONFIG_DIR".to_string(),
            "/kd/opencode/ws-1".to_string()
        )],
    );
    assert_eq!(spec.secret.as_deref(), Some("s-pane"));
    assert_eq!(spec.model_choice, Some(choice("asked", Some("high"))));
    assert_eq!(
        spec.model_delivery,
        Some(ModelDelivery { choice: choice("said", None), via: Via::Native })
    );
    // And the snake_case spelling must NOT be accepted silently.
    let wrong: SpawnSpec = serde_json::from_str(
        r#"{"command": null, "args": [], "env": [],
            "env_defaults": [["K", "V"]], "cwd": null, "cols": 1, "rows": 1}"#,
    )
    .unwrap_or_else(|_| SpawnSpec {
        service: None,
        command: None,
        args: vec![],
        env: vec![],
        env_defaults: vec![],
        cwd: None,
        cols: 1,
        rows: 1,
        secret: None,
        mode: SessionMode::default(),
        model_choice: None,
        model_delivery: None,
    });
    assert!(wrong.env_defaults.is_empty());
}

/// The exact spec the page sent before the mode existed reads as Bytes, as
/// every session was; one naming the Pane mode reads as it.
#[test]
fn a_spawn_spec_without_a_mode_reads_as_bytes_and_a_pane_one_as_pane() {
    let before = r#"{"command": null, "args": [], "env": [], "envDefaults": [],
        "cwd": null, "cols": 80, "rows": 24}"#;
    let spec: SpawnSpec = serde_json::from_str(before).expect("the page's spec reads");
    assert_eq!(spec.mode, SessionMode::Bytes);
    assert_eq!((spec.model_choice, spec.model_delivery), (None, None));
    let pane = r#"{"command": null, "cwd": null, "cols": 80, "rows": 24, "mode": "pane"}"#;
    let spec: SpawnSpec = serde_json::from_str(pane).expect("a Pane spec reads");
    assert_eq!(spec.mode, SessionMode::Pane);
}

/// A spec that names no secret, or an empty one, is a session that is no
/// pane's.
#[test]
fn an_empty_secret_is_none_and_a_given_one_is_held() {
    for none in ["", r#", "secret": """#] {
        assert_eq!(spec_with(none).held_secret(), None, "{none}");
    }
    assert_eq!(
        spec_with(r#", "secret": "s-pane""#).held_secret(),
        Some(Secret::new("s-pane"))
    );
}

#[test]
fn explicit_command_wins() {
    assert_eq!(
        resolve_command(Some("zsh".into()), Some("/bin/bash".into())),
        "zsh"
    );
}

#[test]
fn falls_back_to_shell_then_sh() {
    assert_eq!(resolve_command(None, Some("/bin/bash".into())), "/bin/bash");
    assert_eq!(resolve_command(None, None), "/bin/sh");
}

#[test]
fn blank_command_or_shell_is_ignored() {
    assert_eq!(
        resolve_command(Some("   ".into()), Some("/bin/bash".into())),
        "/bin/bash"
    );
    assert_eq!(resolve_command(None, Some("".into())), "/bin/sh");
}

/// Only a built-in native adapter puts an endpoint before a server: the page
/// can neither send one nor read one back.
#[test]
fn a_client_endpoint_from_the_page_is_never_read() {
    let spec: SpawnSpec = serde_json::from_str(
        r#"{
            "command": "codex", "cols": 80, "rows": 24,
            "service": {"plugin": "p", "key": "k", "command": "codex", "args": [], "env": [],
                "ready": {"kind": "unixSocket", "prefix": "s"}, "clientFlag": "--remote",
                "clientEndpoint": "unix:///page/chosen", "client_endpoint": "unix:///page/chosen"}
        }"#,
    )
    .unwrap();
    let mut service = spec.service.unwrap();
    assert_eq!(service.client_endpoint, None);
    service.client_endpoint = Some("unix:///adapter/front".into());
    let sent = serde_json::to_string(&service).unwrap();
    assert!(!sent.contains("adapter"), "{sent}");
}
