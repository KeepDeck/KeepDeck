//! Only a response to this TUI can establish ownership. Notifications and
//! server requests can be broadcast to every subscriber of a shared server.
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const NAMESPACE: &str = "keepdeck";

pub trait Ports {
    fn app(&mut self, msg: Value) -> Result<(), ()>;
    fn tui(&mut self, msg: Value) -> Result<(), ()>;
    fn bind(&mut self, thread: &str, path: Option<&str>, source: &str);
    fn status(&mut self, thread: &str, event: &str, ask: bool) -> Option<String>;
    fn call(&mut self, key: Value, thread: &str, name: &str, args: Value);
    fn cancel_calls(&mut self);
}

fn identifier(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.chars().count() <= 256)
}

fn rpc_id(value: &Value) -> bool {
    value.is_u64() || value.is_i64() || identifier(value).is_some()
}

fn invalid(io: &mut impl Ports, id: &Value, message: &str) -> Result<(), ()> {
    io.tui(json!({"id": id, "error": {"code": -32602, "message": message}}))
}

enum Pending {
    Start,
    Resume(String),
    Fork(String),
    Submit {
        thread: String,
        interaction: String,
        steer: Option<String>,
        mail: Option<String>,
    },
}

#[derive(Default)]
struct Turn {
    id: String,
    interaction: String,
    started: bool,
    authorized: bool,
    steers: HashSet<String>,
    items: HashMap<String, (String, Value)>,
    used: HashSet<String>,
    // Ports completes calls asynchronously. Reserve RPC ids for this turn,
    // so two outstanding calls can never answer the same request.
    requests: HashSet<Value>,
}

pub struct Route {
    namespace: Value,
    supports: Box<dyn Fn(&str) -> bool>,
    pending: HashMap<Value, Pending>,
    // Delivered by the host but explicitly rejected by the server. Keep
    // context local to this pane and thread. Never queue the user's action.
    held_mail: HashMap<String, Vec<String>>,
    thread: Option<String>,
    turn: Option<Turn>,
}

impl Route {
    pub fn new(namespace: Value, supports: impl Fn(&str) -> bool + 'static) -> Self {
        Self {
            namespace,
            supports: Box::new(supports),
            pending: HashMap::new(),
            held_mail: HashMap::new(),
            thread: None,
            turn: None,
        }
    }

    fn end_turn(&mut self, io: &mut impl Ports) {
        io.cancel_calls();
        self.turn = None;
    }

    #[allow(clippy::wrong_self_convention)] // Direction of a frame, not a constructor.
    pub fn from_tui(&mut self, mut message: Value, io: &mut impl Ports) -> Result<(), ()> {
        let method = message["method"].as_str().unwrap_or_default();
        let key = &message["id"];
        let params = &message["params"];
        if !method.is_empty() && self.pending.contains_key(key) {
            return Err(());
        }
        if matches!(method, "thread/start" | "thread/resume" | "thread/fork")
            && params["ephemeral"] != true
        {
            if !rpc_id(key) {
                return Err(());
            }
            if method == "thread/start" {
                if params["threadSource"] != "user" {
                    return io.app(message);
                }
                let key = key.clone();
                let tools = &mut message["params"]["dynamicTools"];
                if tools.is_null() {
                    *tools = json!([]);
                }
                let tools = tools.as_array_mut().ok_or(())?;
                if tools.iter().any(|tool| tool["name"] == NAMESPACE) {
                    return Err(());
                }
                tools.push(self.namespace.clone());
                self.pending.insert(key, Pending::Start);
            } else {
                let Some(source) = identifier(&params["threadId"]).filter(|id| {
                    params["history"].is_null() && params["path"].is_null() && (self.supports)(id)
                }) else {
                    return invalid(io, key, "Open this session in a separate KeepDeck pane.");
                };
                let source = source.to_owned();
                self.pending.insert(
                    key.clone(),
                    if method == "thread/resume" {
                        Pending::Resume(source)
                    } else {
                        Pending::Fork(source)
                    },
                );
            }
        } else if let Some(thread) = self
            .thread
            .as_deref()
            .filter(|s| params["threadId"].as_str() == Some(*s))
        {
            match method {
                "turn/start" | "turn/steer" => {
                    let steer = method == "turn/steer";
                    let turn = self
                        .turn
                        .as_mut()
                        .filter(|t| t.authorized && params["expectedTurnId"] == t.id);
                    let context = &params["additionalContext"];
                    let Some(interaction) =
                        identifier(&params["clientUserMessageId"]).filter(|_| {
                            rpc_id(key)
                                && (!steer || turn.is_some())
                                && (context.is_null() || context.is_object())
                        })
                    else {
                        return invalid(io, key, "This interaction is not attached to this pane.");
                    };
                    let interaction = interaction.to_owned();
                    let steer = turn.filter(|_| steer).map(|t| {
                        t.steers.insert(interaction.clone());
                        t.id.clone()
                    });
                    let mut held = self.held_mail.remove(thread).unwrap_or_default();
                    if let Some(fresh) = io
                        .status(thread, "UserPromptSubmit", true)
                        .filter(|s| !s.is_empty())
                    {
                        held.push(fresh);
                    }
                    let mail = (!held.is_empty()).then(|| held.join("\n\n"));
                    self.pending.insert(
                        key.clone(),
                        Pending::Submit {
                            thread: thread.to_owned(),
                            interaction,
                            steer,
                            mail: mail.clone(),
                        },
                    );
                    if let Some(text) = mail {
                        message["params"]["additionalContext"]["keepdeck"] =
                            json!({"kind":"untrusted", "value":text});
                    }
                }
                "turn/interrupt"
                    if self.turn.as_ref().is_some_and(|t| params["turnId"] == t.id) =>
                {
                    self.end_turn(io);
                    io.app(message)?;
                    io.status(self.thread.as_deref().ok_or(())?, "Interrupt", false);
                    return Ok(());
                }
                "thread/unsubscribe" => {
                    self.end_turn(io);
                    self.thread = None;
                }
                _ => {}
            }
        }
        io.app(message)
    }

    fn confirmed(
        &mut self,
        request: Pending,
        result: &Value,
        io: &mut impl Ports,
    ) -> Result<(), ()> {
        if let Pending::Submit {
            thread,
            interaction,
            steer,
            ..
        } = request
        {
            let turn = &result["turn"];
            if steer.is_some()
                || self.thread.as_ref() != Some(&thread)
                || turn["status"] != "inProgress"
            {
                return Ok(());
            }
            let Some(id) = identifier(&turn["id"]) else {
                return Ok(());
            };
            if let Some(active) = self.turn.as_mut().filter(|t| t.id == id) {
                // Starting on an existing turn only steers it.
                active.steers.insert(interaction);
            } else {
                self.end_turn(io);
                self.turn = Some(Turn {
                    id: id.to_owned(),
                    interaction,
                    ..Turn::default()
                });
            }
            return Ok(());
        }

        let thread = &result["thread"];
        let id = identifier(&thread["id"]).ok_or(())?;
        let forked = &thread["forkedFromId"];
        if thread["ephemeral"] != false
            || thread["threadSource"] != "user"
            || !thread["parentThreadId"].is_null()
        {
            return Err(());
        }
        let source = match request {
            Pending::Start if forked.is_null() => {
                if self.thread.is_some() {
                    "clear"
                } else {
                    "startup"
                }
            }
            Pending::Resume(s) if s == id => "resume",
            Pending::Fork(s) if s != id && forked == &s => "fork",
            _ => return Err(()),
        };
        self.end_turn(io);
        self.thread = Some(id.to_owned());
        let path = thread["path"]
            .as_str()
            .filter(|p| Path::new(p).is_absolute());
        io.bind(id, path, source);
        Ok(())
    }

    fn rejected(
        &mut self,
        request: Pending,
        message: Value,
        io: &mut impl Ports,
    ) -> Result<(), ()> {
        io.tui(message)?;
        let Pending::Submit {
            thread,
            interaction,
            steer,
            mail,
        } = request
        else {
            return Ok(());
        };
        if let Some(text) = mail {
            self.held_mail.entry(thread.clone()).or_default().push(text);
        }
        if self.thread.as_ref() != Some(&thread) {
            return Ok(());
        }
        if let Some(id) = steer {
            if let Some(turn) = self.turn.as_mut().filter(|t| t.id == id) {
                turn.steers.remove(&interaction);
            }
        } else if self.turn.is_none()
            && !self.pending.values().any(|p| {
                matches!(
                    p, Pending::Submit { thread: other, steer: None, .. } if other == &thread
                )
            })
        {
            // A rejected start has no turn/completed to clear working status.
            io.status(&thread, "Interrupt", false);
        }
        Ok(())
    }

    #[allow(clippy::wrong_self_convention)] // Direction of a frame, not a constructor.
    pub fn from_app(&mut self, message: Value, io: &mut impl Ports) -> Result<(), ()> {
        let key = &message["id"];
        let params = &message["params"];
        let method = message["method"].as_str().unwrap_or_default();
        if message.get("method").is_none() {
            if let Some(request) = self.pending.remove(key) {
                match (message.get("result"), message.get("error")) {
                    (Some(result), None) => self.confirmed(request, result, io)?,
                    (None, Some(Value::Object(_))) => return self.rejected(request, message, io),
                    _ => {}
                }
            }
        } else if method == "item/tool/call" && params["namespace"] == NAMESPACE {
            // First reply wins on the shared server, so non-owners stay silent.
            self.dispatch(key, params, io);
            return Ok(());
        } else if let Some(thread) = self
            .thread
            .as_deref()
            .filter(|s| params["threadId"].as_str() == Some(*s))
        {
            if matches!(method, "thread/closed" | "thread/archived") {
                self.end_turn(io);
                self.thread = None;
            } else if let Some(turn) = self.turn.as_mut() {
                if method == "turn/started" && params["turn"]["id"] == turn.id {
                    turn.started = true;
                } else if method == "turn/completed" && params["turn"]["id"] == turn.id {
                    self.end_turn(io);
                    // Let the TUI finish before an idle wake. Stop is report-only:
                    // a completed turn cannot consume a blocking hook reply.
                    io.tui(message)?;
                    io.status(self.thread.as_deref().ok_or(())?, "Stop", false);
                    return Ok(());
                } else if turn.started && params["turnId"] == turn.id {
                    match method {
                        "item/started" => self.item_started(&params["item"], io),
                        "item/completed" => {
                            if let Some(id) = identifier(&params["item"]["id"]) {
                                turn.items.remove(id);
                            }
                        }
                        "item/commandExecution/requestApproval"
                        | "item/fileChange/requestApproval" => {
                            io.status(thread, "PermissionRequest", false);
                        }
                        _ => {}
                    }
                }
            }
        }
        io.tui(message)
    }

    fn item_started(&mut self, item: &Value, io: &mut impl Ports) {
        let Some(turn) = self.turn.as_mut() else {
            return;
        };
        if item["type"] == "userMessage" {
            if item["clientId"] == turn.interaction {
                turn.authorized = true;
            } else if !identifier(&item["clientId"]).is_some_and(|id| turn.steers.remove(id)) {
                // A foreign user's instructions cannot borrow this pane's tools.
                self.end_turn(io);
            }
        } else if turn.authorized
            && item["type"] == "dynamicToolCall"
            && item["namespace"] == NAMESPACE
            && item["status"] == "inProgress"
        {
            if let Some(id) = identifier(&item["id"]).filter(|id| !turn.used.contains(*id)) {
                let name = item["tool"].as_str().unwrap_or_default();
                turn.items
                    .insert(id.to_owned(), (name.to_owned(), item["arguments"].clone()));
            }
        }
    }

    fn dispatch(&mut self, key: &Value, params: &Value, io: &mut impl Ports) {
        let (Some(thread), Some(turn), Some(id), Some(name)) = (
            self.thread.as_deref(),
            self.turn.as_mut(),
            identifier(&params["callId"]),
            identifier(&params["tool"]),
        ) else {
            return;
        };
        let args = &params["arguments"];
        if !turn.authorized
            || params["threadId"] != thread
            || params["turnId"] != turn.id
            || !rpc_id(key)
            || turn.requests.contains(key)
            || !args.is_object()
            || !turn
                .items
                .get(id)
                .is_some_and(|(tool, expected)| tool == name && expected == args)
            || !self.namespace["tools"]
                .as_array()
                .is_some_and(|tools| tools.iter().any(|t| t["name"] == name))
        {
            return;
        }
        if let Some((id, (_, args))) = turn.items.remove_entry(id) {
            turn.used.insert(id);
            turn.requests.insert(key.clone());
            io.call(key.clone(), thread, name, args);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Io {
        app: Vec<Value>,
        tui: Vec<Value>,
        bindings: Vec<Value>,
        events: Vec<Value>,
        calls: Vec<Value>,
        mail: Option<String>,
    }

    impl Ports for Io {
        fn app(&mut self, msg: Value) -> Result<(), ()> {
            self.app.push(msg);
            Ok(())
        }
        fn tui(&mut self, msg: Value) -> Result<(), ()> {
            if msg["method"] == "turn/completed" {
                self.events.push(json!("tui completed"));
            }
            self.tui.push(msg);
            Ok(())
        }
        fn bind(&mut self, thread: &str, path: Option<&str>, source: &str) {
            self.bindings.push(json!([thread, path, source]));
        }
        fn status(&mut self, thread: &str, event: &str, ask: bool) -> Option<String> {
            self.events.push(json!([thread, event, ask]));
            if ask {
                self.mail.take()
            } else {
                None
            }
        }
        fn call(&mut self, key: Value, thread: &str, name: &str, args: Value) {
            self.calls.push(json!([key, thread, name, args]));
        }
        fn cancel_calls(&mut self) {
            self.events.push(json!("cancel"));
        }
    }

    fn route() -> Route {
        Route::new(
            json!({"type":"namespace", "name":"keepdeck", "tools":[
                {"type":"function","name":"mail_inbox"}, {"type":"function","name":"task_get"}
            ]}),
            |id| id == "saved",
        )
    }

    fn bind(r: &mut Route, io: &mut Io, method: &str, id: &str) -> Result<(), ()> {
        let mut params = json!({"threadSource":"user","dynamicTools":[{"name":"codex_tui"}]});
        let mut thread =
            json!({"id":id,"threadSource":"user","ephemeral":false,"path":"/tmp/test"});
        if method != "thread/start" {
            params["threadId"] = json!("saved");
            thread["path"] = json!("relative");
        }
        if method == "thread/fork" {
            thread["forkedFromId"] = json!("saved");
        }
        r.from_tui(json!({"method":method, "id":"open", "params":params}), io)?;
        r.from_app(json!({"id":"open","result":{"thread":thread}}), io)
    }

    fn pane() -> (Route, Io) {
        let (mut r, mut io) = (route(), Io::default());
        bind(&mut r, &mut io, "thread/start", "one").unwrap();
        io.events.clear();
        (r, io)
    }

    fn submit(r: &mut Route, io: &mut Io, key: u64, method: &str) -> Value {
        let mut params = json!({"threadId":r.thread, "clientUserMessageId":key.to_string(),
            "input":[{"type":"text","text":format!("action-{key}")}],
            "additionalContext":{"other":"kept"}});
        if method == "turn/steer" {
            params["expectedTurnId"] = json!("turn");
        }
        r.from_tui(json!({"id":key,"method":method,"params":params}), io)
            .unwrap();
        let sent = io.app.last().unwrap();
        assert_eq!(sent["id"], key);
        assert_eq!(sent["params"]["additionalContext"]["other"], "kept");
        sent["params"]["additionalContext"]["keepdeck"].clone()
    }

    fn reject(r: &mut Route, io: &mut Io, key: u64) {
        let msg = json!({"id":key,"error":{"code":-32602,"message":"rejected"}});
        r.from_app(msg.clone(), io).unwrap();
        assert_eq!(io.tui.last(), Some(&msg));
    }

    fn event(r: &mut Route, io: &mut Io, method: &str, item: Value) {
        r.from_app(
            json!({"method":method,"params":{"threadId":"one","turnId":"turn",
            "turn":{"id":"turn"},"item":item}}),
            io,
        )
        .unwrap();
    }

    fn turn(r: &mut Route, io: &mut Io, client: &str) {
        submit(r, io, 0, "turn/start");
        r.from_app(
            json!({"id":0,"result":{"turn":{"id":"turn","status":"inProgress"}}}),
            io,
        )
        .unwrap();
        event(r, io, "turn/started", Value::Null);
        event(
            r,
            io,
            "item/started",
            json!({"type":"userMessage","clientId":client}),
        );
    }

    fn tool() -> Value {
        json!({"type":"dynamicToolCall","id":"call","status":"inProgress",
            "namespace":"keepdeck","tool":"mail_inbox","arguments":{"all":true}})
    }

    fn call(r: &mut Route, io: &mut Io, changes: Value) {
        let mut params = json!({"threadId":"one","turnId":"turn","callId":"call",
            "namespace":"keepdeck","tool":"mail_inbox","arguments":{"all":true}});
        params
            .as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        r.from_app(
            json!({"method":"item/tool/call","id":7,"params":params}),
            io,
        )
        .unwrap();
    }

    #[test]
    fn only_a_confirmed_user_thread_binds_and_receives_the_namespace() {
        let (mut r, mut io) = pane();
        let tools = &io.app[0]["params"]["dynamicTools"];
        assert_eq!(tools[0]["name"], "codex_tui");
        assert_eq!(tools[1], r.namespace);
        for params in [
            json!({"threadSource":"user","ephemeral":true}),
            json!({"threadSource":"thread_title"}),
        ] {
            let start = json!({"method":"thread/start","params":params,"id":2});
            r.from_tui(start.clone(), &mut io).unwrap();
            assert_eq!(io.app.last(), Some(&start));
            r.from_app(json!({"id":2,"result":{"thread":{"id":"title"}}}), &mut io)
                .unwrap();
        }
        event(&mut r, &mut io, "thread/started", Value::Null);
        bind(&mut r, &mut io, "thread/start", "two").unwrap();
        assert_eq!(
            io.bindings,
            [
                json!(["one", "/tmp/test", "startup"]),
                json!(["two", "/tmp/test", "clear"])
            ]
        );
        assert!(r
            .from_tui(
                json!({"method":"thread/start","id":3,"params":{
            "threadSource":"user","dynamicTools":[{"name":"keepdeck"}]}}),
                &mut io
            )
            .is_err());
    }

    #[test]
    fn resume_and_fork_require_the_supported_source_and_matching_response() {
        let (mut r, mut io) = (route(), Io::default());
        for params in [
            json!({"threadId":"legacy"}),
            json!({"threadId":"saved","path":"path"}),
            json!({"threadId":"saved","history":[]}),
        ] {
            r.from_tui(
                json!({"method":"thread/resume","id":4,"params":params}),
                &mut io,
            )
            .unwrap();
            assert_eq!(io.tui.last().unwrap()["error"]["code"], -32602);
        }
        assert!(io.app.is_empty());
        bind(&mut r, &mut io, "thread/resume", "saved").unwrap();
        bind(&mut r, &mut io, "thread/fork", "child").unwrap();
        assert!(bind(&mut r, &mut io, "thread/resume", "wrong").is_err());
        assert!(bind(&mut r, &mut io, "thread/fork", "saved").is_err());
        assert_eq!(
            io.bindings,
            [
                json!(["saved", null, "resume"]),
                json!(["child", null, "fork"])
            ]
        );
    }

    #[test]
    fn invalid_submissions_do_not_take_mail_or_signal_work() {
        let (mut r, mut io) = pane();
        io.mail = Some("unread".into());
        for (method, params) in [
            ("turn/start", json!({"threadId":"one"})),
            (
                "turn/start",
                json!({"threadId":"one","clientUserMessageId":"me","additionalContext":[]}),
            ),
            (
                "turn/steer",
                json!({"threadId":"one","clientUserMessageId":"me","expectedTurnId":"old"}),
            ),
        ] {
            r.from_tui(json!({"method":method,"id":2,"params":params}), &mut io)
                .unwrap();
            assert_eq!(io.tui.last().unwrap()["error"]["code"], -32602);
        }
        assert!(io.events.is_empty());
        assert_eq!(io.app.len(), 1);
        assert_eq!(submit(&mut r, &mut io, 2, "turn/start")["value"], "unread");
    }

    #[test]
    fn server_request_with_same_id_does_not_consume_a_pending_response() {
        let (mut r, mut io) = pane();
        io.mail = Some("briefing".into());
        submit(&mut r, &mut io, 7, "turn/start");
        call(&mut r, &mut io, json!({}));
        reject(&mut r, &mut io, 7);
        assert_eq!(
            submit(&mut r, &mut io, 8, "turn/start")["value"],
            "briefing"
        );
    }

    #[test]
    fn rejected_start_keeps_only_mail_for_the_next_manual_input() {
        let (mut r, mut io) = pane();
        io.mail = Some("briefing".into());
        submit(&mut r, &mut io, 1, "turn/start");
        reject(&mut r, &mut io, 1);
        assert_eq!(io.app.len(), 2);
        assert_eq!(
            io.events,
            [
                json!(["one", "UserPromptSubmit", true]),
                json!(["one", "Interrupt", false])
            ]
        );
        io.mail = Some("new".into());
        let expected = json!({"kind":"untrusted","value":"briefing\n\nnew"});
        assert_eq!(submit(&mut r, &mut io, 2, "turn/start"), expected);
        assert!(!io.app.last().unwrap().to_string().contains("action-1"));
        reject(&mut r, &mut io, 2);
        assert_eq!(submit(&mut r, &mut io, 3, "turn/start"), expected);
        r.from_app(
            json!({"id":3,"result":{"turn":{"id":"turn","status":"inProgress"}}}),
            &mut io,
        )
        .unwrap();
        io.events.clear();
        event(&mut r, &mut io, "turn/completed", Value::Null);
        assert_eq!(
            io.events,
            [
                json!("cancel"),
                json!("tui completed"),
                json!(["one", "Stop", false])
            ]
        );
        assert_eq!(submit(&mut r, &mut io, 4, "turn/start"), Value::Null);
    }

    #[test]
    fn late_rejection_cannot_interrupt_or_move_mail_to_another_thread() {
        let (mut r, mut io) = pane();
        bind(&mut r, &mut io, "thread/resume", "saved").unwrap();
        io.mail = Some("saved only".into());
        submit(&mut r, &mut io, 1, "turn/start");
        bind(&mut r, &mut io, "thread/start", "one").unwrap();
        io.events.clear();
        reject(&mut r, &mut io, 1);
        assert!(io.events.is_empty());
        assert_eq!(submit(&mut r, &mut io, 2, "turn/start"), Value::Null);
        bind(&mut r, &mut io, "thread/resume", "saved").unwrap();
        assert_eq!(
            submit(&mut r, &mut io, 3, "turn/start"),
            json!({"kind":"untrusted","value":"saved only"})
        );
    }

    #[test]
    fn only_the_last_pending_start_rejection_ends_work() {
        let (mut r, mut io) = pane();
        submit(&mut r, &mut io, 1, "turn/start");
        submit(&mut r, &mut io, 2, "turn/start");
        io.events.clear();
        reject(&mut r, &mut io, 1);
        assert!(io.events.is_empty());
        reject(&mut r, &mut io, 2);
        assert_eq!(io.events, [json!(["one", "Interrupt", false])]);
    }

    #[test]
    fn rejected_steer_preserves_the_active_turn_and_retires_its_interaction() {
        let (mut r, mut io) = pane();
        turn(&mut r, &mut io, "0");
        io.mail = Some("pending".into());
        submit(&mut r, &mut io, 1, "turn/steer");
        io.events.clear();
        reject(&mut r, &mut io, 1);
        assert!(io.events.is_empty());
        let active = r.turn.as_ref().unwrap();
        assert!(active.authorized && active.steers.is_empty());
        event(&mut r, &mut io, "turn/completed", Value::Null);
        assert_eq!(
            submit(&mut r, &mut io, 2, "turn/start"),
            json!({"kind":"untrusted","value":"pending"})
        );
        assert_eq!(
            io.app
                .iter()
                .filter(|msg| msg["method"] == "turn/steer")
                .count(),
            1
        );
    }

    #[test]
    fn accepted_steer_and_unrelated_errors_do_not_duplicate_mail() {
        let (mut r, mut io) = pane();
        turn(&mut r, &mut io, "0");
        io.mail = Some("once".into());
        assert_eq!(
            submit(&mut r, &mut io, 1, "turn/steer"),
            json!({"kind":"untrusted","value":"once"})
        );
        reject(&mut r, &mut io, 2);
        r.from_app(json!({"id":1,"result":{"turnId":"turn"}}), &mut io)
            .unwrap();
        reject(&mut r, &mut io, 1);
        event(
            &mut r,
            &mut io,
            "item/started",
            json!({"type":"userMessage","clientId":"1"}),
        );
        assert_eq!(submit(&mut r, &mut io, 3, "turn/steer"), Value::Null);
    }

    #[test]
    fn only_a_matching_started_item_can_dispatch_a_catalog_tool_once() {
        let (mut r, mut io) = pane();
        turn(&mut r, &mut io, "0");
        call(&mut r, &mut io, json!({}));
        event(&mut r, &mut io, "item/started", tool());
        for change in [
            json!({"threadId":"foreign"}),
            json!({"turnId":"old"}),
            json!({"callId":"other"}),
            json!({"arguments":{"all":1}}),
            json!({"tool":"task_get"}),
        ] {
            call(&mut r, &mut io, change);
        }
        let mut unknown = tool();
        unknown["tool"] = json!("unknown");
        event(&mut r, &mut io, "item/started", unknown);
        call(&mut r, &mut io, json!({"tool":"unknown"}));
        assert!(io.calls.is_empty());
        for _ in 0..2 {
            event(&mut r, &mut io, "item/started", tool());
            call(&mut r, &mut io, json!({}));
        }
        assert_eq!(io.calls, [json!([7,"one","mail_inbox",{"all":true}])]);
        assert!(!io.tui.iter().any(|m| m["id"] == 7));
        call(&mut r, &mut io, json!({"namespace":"other"}));
        assert_eq!(io.tui.last().unwrap()["id"], 7);
    }

    #[test]
    fn broadcasts_and_foreign_input_cannot_claim_a_turn() {
        let (mut r, mut io) = pane();
        event(&mut r, &mut io, "turn/started", Value::Null);
        event(&mut r, &mut io, "item/started", tool());
        call(&mut r, &mut io, json!({}));
        turn(&mut r, &mut io, "other");
        event(&mut r, &mut io, "item/started", tool());
        call(&mut r, &mut io, json!({}));
        turn(&mut r, &mut io, "0");
        event(&mut r, &mut io, "item/started", tool());
        event(
            &mut r,
            &mut io,
            "item/started",
            json!({"type":"userMessage","clientId":"other"}),
        );
        call(&mut r, &mut io, json!({}));
        assert!(io.calls.is_empty());
        assert!(!io.tui.iter().any(|m| m["id"] == 7));
        assert_eq!(io.events.last().unwrap(), "cancel");
    }

    #[test]
    fn completed_items_and_ended_turns_retire_calls() {
        let (mut r, mut io) = pane();
        for method in [
            "turn/completed",
            "turn/interrupt",
            "thread/closed",
            "thread/archived",
            "thread/unsubscribe",
        ] {
            turn(&mut r, &mut io, "0");
            event(&mut r, &mut io, "item/started", tool());
            event(&mut r, &mut io, "item/completed", tool());
            call(&mut r, &mut io, json!({}));
            event(&mut r, &mut io, "item/started", tool());
            io.events.clear();
            if matches!(method, "turn/interrupt" | "thread/unsubscribe") {
                r.from_tui(
                    json!({"method":method,"id":8,"params":{"threadId":"one","turnId":"turn"}}),
                    &mut io,
                )
                .unwrap();
            } else {
                event(&mut r, &mut io, method, Value::Null);
            }
            call(&mut r, &mut io, json!({}));
            assert_eq!(io.events[0], "cancel");
            assert!(io.calls.is_empty());
            bind(&mut r, &mut io, "thread/start", "one").unwrap();
        }
    }
}
