//! Only the process running in this PTY has these two local connections.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

const LIMIT: u64 = 8 * 1024 * 1024;

pub(super) struct Deck {
    agent: &'static str,
    socket: String,
    client: String,
    bridge: Value,
}

fn absolute(s: &Value) -> Option<String> {
    s.as_str()
        .filter(|v| Path::new(v).is_absolute())
        .map(String::from)
}

pub(super) fn line(input: impl Read) -> Option<Value> {
    let mut line = Vec::new();
    BufReader::new(input.take(LIMIT))
        .read_until(b'\n', &mut line)
        .ok()?;
    serde_json::from_slice(&line).ok()
}

impl Deck {
    pub fn new(agent: &'static str, deck: &Value, bridge: Value) -> Option<Self> {
        absolute(&bridge["socket"])?;
        if bridge["v"] != 3
            || bridge["token"].as_str()?.is_empty()
            || bridge["pane"].as_str()?.is_empty()
        {
            return None;
        }
        Some(Self {
            agent,
            socket: absolute(&deck["path"])?,
            client: deck["client"].as_str()?.to_owned(),
            bridge,
        })
    }

    fn request(&self, method: &str, params: Value, timeout: u64) -> Option<Value> {
        let mut stream = UnixStream::connect(&self.socket).ok()?;
        stream
            .set_read_timeout(Some(Duration::from_secs(timeout)))
            .ok()?;
        stream
            .set_write_timeout(Some(Duration::from_secs(3)))
            .ok()?;
        let greeting =
            json!({"jsonrpc":"2.0","method":"deck/client","params":{"token":self.client}});
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params});
        write!(stream, "{greeting}\n{request}\n").ok()?;
        let mut reply = line(stream)?;
        if reply["id"] != 1 || reply.get("error").is_some() {
            return None;
        }
        Some(reply["result"].take())
    }

    pub fn tools(&self) -> Option<Value> {
        Some(self.request("tools/list", json!({}), 4)?["tools"].take())
    }
    pub fn call(&self, name: &str, args: Value) -> Option<Value> {
        self.request("tools/call", json!({"name":name,"arguments":args}), 120)
    }
    // One HTTP request per connection. The bridge replies with
    // Content-Length and closes, including on an empty acknowledgement.
    pub fn post(&self, kind: &str, mut payload: Value) -> Option<Value> {
        payload["agent"] = json!(self.agent);
        payload["reporter"] = json!(std::process::id().to_string());
        let body = json!({"v":3,"type":kind,"paneId":self.bridge["pane"],"token":self.bridge["token"],"payload":payload}).to_string();
        let mut stream = UnixStream::connect(self.bridge["socket"].as_str()?).ok()?;
        let timeout = Some(Duration::from_secs(3));
        stream.set_read_timeout(timeout).ok()?;
        stream.set_write_timeout(timeout).ok()?;
        write!(stream,"POST /envelope HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",body.len(),body).ok()?;
        let mut reply = String::new();
        stream.take(LIMIT).read_to_string(&mut reply).ok()?;
        let (header, body) = reply.split_once("\r\n\r\n")?;
        if !header.starts_with("HTTP/1.1 200 ") {
            return None;
        }
        serde_json::from_str(body).ok()
    }

    pub fn bind(&self, session: &str, path: Option<&str>, source: &str) {
        let mut binding = json!({"sessionId":session,"source":source});
        if let Some(path) = path.filter(|p| Path::new(p).is_absolute()) {
            binding["transcriptPath"] = json!(path);
        }
        self.post("session.bound", binding);
    }
}
