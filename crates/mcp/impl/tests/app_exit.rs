//! Alone in its process: the app's exit closes the register of helpers for good.
use std::sync::Mutex;
use std::time::Duration;

use keepdeck_mcp_connections::Connections;
use serde_json::json;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Lines;
impl log::Log for Lines {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        LINES.lock().unwrap().push(format!("{} {}", record.level(), record.args()));
    }
    fn flush(&self) {}
}

#[tokio::test]
async fn a_server_the_exit_stops_is_not_logged_as_one_that_ended() {
    log::set_logger(&Lines).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    let script = r#"echo private >&2
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -nE 's/.*"id":([0-9]+).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"serverInfo\":{\"name\":\"fixture\",\"version\":\"1\"}}}";;
    *'"id"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32601,\"message\":\"unknown\"}}";;
  esac
done"#;
    let server = serde_json::from_value(json!({
        "name": "memory", "transport": "stdio", "command": "/bin/sh", "args": ["-c", script], "env": {},
    }));
    let pool = Connections::new("test-host");
    let _lease = pool.attach("a", "/", vec![server.unwrap()]).unwrap();
    pool.request("a", "memory", "initialize", json!({})).await.unwrap();
    keepdeck_proc::stop_all(Duration::from_secs(2));

    let end = || LINES.lock().unwrap().iter().find(|line| line.contains("signal")).cloned();
    let line = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Some(line) = end() {
                return line;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    let line = line.await.expect("its end is logged");
    assert!(line.starts_with("INFO") && !line.contains("private"), "{line}");
}
