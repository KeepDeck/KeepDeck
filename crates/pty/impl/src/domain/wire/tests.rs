//! The spawn request as the page writes it, and the rules that read it.

use super::*;

#[test]
fn native_clients_require_both_identities_and_no_handoff() {
    let mut keys = SpawnSecrets::default();
    assert!(!keys.admits_client(None));
    keys.mcp = Some("m".into());
    keys.bridge = Some(String::new());
    assert!(!keys.admits_client(None));
    keys.bridge = Some("b".into());
    assert!(!keys.admits_client(Some("operation")));
    assert!(keys.admits_client(None));
    keys.mcp = Some(String::new());
    assert!(!keys.admits_client(None));
    keys.mcp = None;
    assert!(!keys.admits_client(None));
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
            "secrets": { "mcp": "s-mcp", "bridge": "s-bridge" }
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
    assert_eq!(spec.secrets.mcp.as_deref(), Some("s-mcp"));
    assert_eq!(spec.secrets.bridge.as_deref(), Some("s-bridge"));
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
        secrets: SpawnSecrets::default(),
        mode: SessionMode::default(),
    });
    assert!(wrong.env_defaults.is_empty());
}

/// A spec in the form sent before spawns carried secrets still reads,
/// and names none: a session that is no pane's. So does one that names
/// a single door's.
#[test]
fn a_spawn_spec_without_secrets_or_with_one_still_reads() {
    let old: SpawnSpec = serde_json::from_str(
        r#"{"command": null, "args": [], "env": [], "envDefaults": [], "cwd": null, "cols": 1, "rows": 1}"#,
    )
    .expect("a spec without secrets reads");
    assert!(old.secrets.mcp.is_none() && old.secrets.bridge.is_none());
    let one: SpawnSpec = serde_json::from_str(
        r#"{"command": null, "cols": 1, "rows": 1, "cwd": null, "secrets": { "bridge": "s-bridge" }}"#,
    )
    .expect("a spec with one secret reads");
    assert!(one.secrets.mcp.is_none());
    assert_eq!(one.secrets.bridge.as_deref(), Some("s-bridge"));
}

/// The exact spec the page sent before the mode existed reads as Bytes, as
/// every session was; one naming the Pane mode reads as it.
#[test]
fn a_spawn_spec_without_a_mode_reads_as_bytes_and_a_pane_one_as_pane() {
    let before = r#"{"command": null, "args": [], "env": [], "envDefaults": [],
        "cwd": null, "cols": 80, "rows": 24, "secrets": {}}"#;
    let spec: SpawnSpec = serde_json::from_str(before).expect("the page's spec reads");
    assert_eq!(spec.mode, SessionMode::Bytes);
    let pane = r#"{"command": null, "cwd": null, "cols": 80, "rows": 24, "mode": "pane"}"#;
    let spec: SpawnSpec = serde_json::from_str(pane).expect("a Pane spec reads");
    assert_eq!(spec.mode, SessionMode::Pane);
}

#[test]
fn an_empty_secret_is_none_and_a_given_one_is_held() {
    let held = SpawnSecrets {
        mcp: Some(String::new()),
        bridge: Some("s-bridge".into()),
    }
    .held();
    assert_eq!(
        held,
        PaneSecrets {
            mcp: None,
            bridge: Some(Secret::new("s-bridge"))
        }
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
