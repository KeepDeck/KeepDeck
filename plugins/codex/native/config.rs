//! Per-thread Codex configuration. MCP shims receive only the scoped
//! credential. Reporters read their separate credential from the private
//! pane directory, never from arguments or the server environment.
use super::{Grant, Settings, SpawnSpec};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path, sync::LazyLock};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Protocol {
    pub minimum_version: [u64; 3],
    status_hooks: BTreeMap<String, String>,
    mail_channels: Vec<Channel>,
    context_events: Vec<String>,
    context_limit: u64,
    default_timeout: u64,
    timeouts: BTreeMap<String, u64>,
}

#[derive(Deserialize)]
struct Channel {
    event: String,
}

pub(super) fn protocol() -> &'static Protocol {
    static SPEC: LazyLock<Protocol> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../src/protocol.json")).expect("bundled Codex protocol")
    });
    &SPEC
}

pub(super) const LIST_CHANGED: &str = "features.mcp_tool_list_changed";

pub(super) fn configure(
    spec: &SpawnSpec,
    settings: &Settings,
    grant: &Grant,
    profile: &Path,
) -> Result<Value, String> {
    let host = std::env::current_exe().map_err(|_| "missing KeepDeck executable")?;
    // Release idle thread resources (including stdio shims) when the last
    // subscriber leaves, even while other panes keep the server alive.
    // Codex lists tools before the terminal is live and gets only the common
    // ones. By default it then ignores tools/list_changed and never asks again.
    let mut config = json!({"thread_unload_delay_secs":0});
    config[LIST_CHANGED] = json!(true);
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
        let mut server = json!({"command":host,"args":args,"env":{"KEEPDECK_BRIDGE":env}});
        // KeepDeck's own tools run without Codex's approval check. The user's
        // library servers keep it.
        if name == "keepdeck" {
            server["default_tools_approval_mode"] = "approve".into();
        }
        config[key] = server;
    }
    let raw = &spec
        .env
        .iter()
        .find(|(k, _)| k == "KEEPDECK_BRIDGE")
        .ok_or("missing bridge")?
        .1;
    let mut bridge: Value = serde_json::from_str(raw).map_err(|_| "invalid bridge")?;
    if bridge["pane"] != grant.activation.pane.to_string()
        || bridge["token"].as_str() != spec.secret.as_deref()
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
    let spec = protocol();
    let identity = std::iter::once(("SessionStart", "session"));
    let status = spec
        .status_hooks
        .keys()
        .map(|event| (event.as_str(), "status"));
    for (event, script) in identity.chain(status) {
        let key = &spec.status_hooks[event];
        let ask = script == "status" && spec.mail_channels.iter().any(|ch| ch.event == event);
        let dir = profile.display();
        let ask = if ask { " --ask" } else { "" };
        let command =
            format!("KEEPDECK_BRIDGE=$(cat '{dir}/hook') exec /bin/sh '{dir}/{script}' codex{ask}");
        let mut hook = json!({"command":command,"type":"command"});
        if script == "status" && spec.context_events.iter().any(|name| name == event) {
            hook["additionalContextLimit"] = json!(spec.context_limit);
        }
        let mut normalized = hook.clone();
        normalized["async"] = json!(false);
        normalized["timeout"] = json!(spec.timeouts.get(event).unwrap_or(&spec.default_timeout));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hooks_match_the_direct_client_contract() {
        // trust.test.ts reads the same commands, handler indices and fingerprints.
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../tests/hook-trust.json")).unwrap();
        let mut config = json!({});
        arm_hooks(&mut config, Path::new("/fixture"));
        for case in cases {
            let rule = &case["rule"];
            let event = rule["event"].as_str().unwrap();
            let index = case["index"].as_u64().unwrap() as usize;
            let hook = &config[format!("hooks.{event}")][0]["hooks"][index];
            assert_eq!(hook["command"], rule["command"]);
            assert_eq!(
                hook.get("additionalContextLimit"),
                rule.get("additionalContextLimit")
            );
            assert_eq!(
                config["hooks.state"][case["key"].as_str().unwrap()]["trusted_hash"],
                case["hash"]
            );
        }
    }
}
