//! Per-thread Codex configuration. MCP shims receive only the scoped
//! credential. Reporters read their separate credential from the private
//! pane directory, never from arguments or the server environment.
use super::{Grant, Settings, SpawnSpec};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) fn configure(
    spec: &SpawnSpec,
    settings: &Settings,
    grant: &Grant,
    profile: &Path,
) -> Result<Value, String> {
    let host = std::env::current_exe().map_err(|_| "missing KeepDeck executable")?;
    // Release idle thread resources (including stdio shims) when the last
    // subscriber leaves, even while other panes keep the server alive.
    let mut config = json!({"thread_unload_delay_secs":0});
    if !Path::new(&settings.socket).is_absolute() {
        return Err("invalid KeepDeck socket".into());
    }
    for name in std::iter::once("keepdeck").chain(settings.library.iter().map(String::as_str)) {
        let key = format!("mcp_servers.{name}");
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || config.get(&key).is_some()
        {
            return Err("invalid or duplicate Codex MCP server name".into());
        }
        let mut args = vec!["--mcp-shim", settings.socket.as_str()];
        if name != "keepdeck" {
            args.extend(["--library", name]);
        }
        let env = json!({"token": grant.client.expose()}).to_string();
        config[key] = json!({"command":host,"args":args,"env":{"KEEPDECK_BRIDGE":env}});
    }
    let raw = &spec
        .env
        .iter()
        .find(|(k, _)| k == "KEEPDECK_BRIDGE")
        .ok_or("missing bridge")?
        .1;
    let mut bridge: Value = serde_json::from_str(raw).map_err(|_| "invalid bridge")?;
    if bridge["pane"] != grant.activation.pane.to_string()
        || bridge["token"].as_str() != spec.secrets.bridge.as_deref()
    {
        return Err("Codex bridge does not belong to this pane".into());
    }
    bridge["token"] = grant.hook.expose().into();
    for (name, body) in [
        ("hook", bridge.to_string()),
        (
            "session",
            include_str!("../resources/kd-session-hook.sh").to_owned(),
        ),
        (
            "status",
            include_str!("../resources/kd-status-hook.sh").to_owned(),
        ),
    ] {
        std::fs::write(profile.join(name), body).map_err(|_| "cannot prepare Codex reporters")?;
    }
    arm_hooks(&mut config, profile);
    Ok(config)
}

fn arm_hooks(config: &mut Value, profile: &Path) {
    // Match the direct client's rules (trust.ts). The fingerprint hashes
    // normalized defaults, even when omitted from the declared command.
    let mut trust = json!({});
    for (event, key, script, ask) in [
        ("SessionStart", "session_start", "session", false),
        ("SessionStart", "session_start", "status", true),
        ("UserPromptSubmit", "user_prompt_submit", "status", true),
        ("PreModelRequest", "pre_model_request", "status", false),
        ("Stop", "stop", "status", true),
        ("PermissionRequest", "permission_request", "status", false),
        ("PostToolUse", "post_tool_use", "status", true),
        ("Interrupt", "interrupt", "status", false),
        ("PostCompact", "post_compact", "status", false),
    ] {
        let dir = profile.display();
        let ask = if ask { " --ask" } else { "" };
        let command =
            format!("KEEPDECK_BRIDGE=$(cat '{dir}/hook') exec /bin/sh '{dir}/{script}' codex{ask}");
        let mut hook = json!({"command":command,"type":"command"});
        if script == "status"
            && matches!(event, "SessionStart" | "UserPromptSubmit" | "PostToolUse")
        {
            hook["additionalContextLimit"] = json!(0);
        }
        let mut normalized = hook.clone();
        normalized["async"] = json!(false);
        normalized["timeout"] = json!(if event == "Interrupt" { 1 } else { 600 });
        let mut fingerprint = json!({"event_name":key,"hooks":[normalized]});
        fingerprint.sort_all_objects();
        let hash = format!(
            "sha256:{:x}",
            Sha256::digest(serde_json::to_vec(&fingerprint).unwrap())
        );
        let group = &mut config[format!("hooks.{event}")];
        if group.is_null() {
            *group = json!([{"hooks":[]}]);
        }
        let hooks = group[0]["hooks"].as_array_mut().unwrap();
        let index = hooks.len();
        trust[format!("/<session-flags>/config.toml:{key}:0:{index}")] =
            json!({"trusted_hash":hash});
        hooks.push(hook);
    }
    config["hooks.state"] = trust;
}
