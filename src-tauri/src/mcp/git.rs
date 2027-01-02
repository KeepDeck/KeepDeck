//! Decode only the original scalar MCP arguments. The main page can admit
//! a pending request, never replace its operation or its arguments.
use keepdeck_discussions::recipients::{Addressee, Addressees, Holder, Place, Team};
use keepdeck_discussions_api::{
    Message, PublicationLookup, Request, ReviewPage, ReviewRound, Revision, Slice, ThreadAction,
};
use keepdeck_git_operations::{
    domain::{
        talk::marked,
        wire::{GitLocalRequest, GitLocalView},
    },
    infrastructure::review::{Action, Pane, ReviewRequest},
};
use keepdeck_mcp_connections::ProtectedTools;
use serde::{
    de::{DeserializeOwned, Error, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{Map, Value};

/// Where the two commits of a comparison come from.
pub(crate) enum Origin {
    /// The branch as it is now, against this base.
    Base(String),
    /// What a published round compared.
    Round(ReviewRound),
    /// A comparison already opened in this session.
    Opened(String),
}

pub(crate) enum Intent {
    Changes,
    Compare(Origin),
    Diff(GitLocalRequest),
    File {
        comparison: String,
        index: u32,
    },
    Lines {
        file: String,
        side: Pane,
        first: u32,
        end: u32,
    },
    More {
        cursor: String,
    },
    /// Read published text by its IDs, with no code open.
    Talk {
        review_uid: String,
        slice: Slice,
    },
    PastDrafts {
        review_uid: String,
    },
    /// An operation on stored review data, without opening code.
    Stored(Request),
    Review {
        file: String,
        snapshot: Option<String>,
        action: ReviewRequest,
    },
}

/// What a call asks for, before the owner of the seats has said who it names.
pub(crate) enum Ask {
    Ready(Intent),
    Publish(Publish),
}

impl From<Intent> for Ask {
    fn from(intent: Intent) -> Self {
        Self::Ready(intent)
    }
}

/// A publication whose recipients are still as the agent wrote them.
pub(crate) struct Publish {
    to: Addressees,
    code: Option<(String, String)>,
    review_uid: String,
    round: u32,
    selected: Vec<Revision>,
    key: String,
}

impl Publish {
    pub(crate) fn addressed<'a>(
        self,
        team: &Team,
        holder: impl Fn(&Place) -> Option<&'a Holder>,
    ) -> Option<Intent> {
        let recipients = self.to.resolve(team, holder)?;
        let (review_uid, round, selected, key) =
            (self.review_uid, self.round, self.selected, self.key);
        Some(match self.code {
            Some((file, snapshot)) => Intent::Review {
                file,
                snapshot: Some(snapshot),
                action: Action::Publish {
                    review_uid,
                    round,
                    selected,
                    recipients,
                    key,
                    notification_message: None,
                }
                .prepare(),
            },
            None => Intent::Stored(Request::Publish {
                review_uid,
                round,
                selected,
                recipients,
                key,
                message: None,
            }),
        })
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all_fields = "camelCase",
    rename_all = "camelCase",
    deny_unknown_fields
)]
enum Recipient {
    User,
    Agent {
        assignment_uuid: Option<String>,
        role: Option<String>,
    },
}

impl Recipient {
    fn addressee(self) -> Option<Addressee> {
        match self {
            Self::User => Some(Addressee::User),
            Self::Agent {
                assignment_uuid: Some(uuid),
                role: None,
            } => Some(Addressee::Assignment(uuid)),
            Self::Agent {
                assignment_uuid: None,
                role: Some(role),
            } => Some(Addressee::Role(role)),
            Self::Agent { .. } => None,
        }
    }
}

/// Read one by one, to stop at the entry with which the list is refused.
struct Recipients(Addressees);

impl<'de> Deserialize<'de> for Recipients {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = Recipients;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a list of recipients")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Recipients, A::Error> {
                let mut to = Addressees::default();
                while let Some(next) = seq.next_element::<Recipient>()? {
                    let who = next
                        .addressee()
                        .ok_or_else(|| A::Error::custom("either role or assignmentUuid"))?;
                    if !to.add(who) {
                        return Err(A::Error::custom("too many recipients"));
                    }
                }
                Ok(Recipients(to))
            }
        }
        from.deserialize_seq(List)
    }
}

pub(super) fn routes() -> ProtectedTools<Ask> {
    let mut routes = ProtectedTools::<Ask>::new();
    for tool in [
        "changes",
        "compare",
        "diff",
        "lines",
        "more",
        "drafts",
        "discard",
        "reviews",
        "review",
        "create",
        "edit",
        "reply",
        "publish",
        "present",
        "transition",
        "deliveries",
        "open",
        "thread",
        "updates",
    ] {
        routes.insert(
            format!("keepdeck_git_{tool}"),
            Box::new(move |_, _, args| Args(args.as_object()?.clone()).decode(tool)),
        );
    }
    routes
}

struct Args(Map<String, Value>);

impl Args {
    fn take<T: DeserializeOwned>(&mut self, field: &str) -> Option<T> {
        serde_json::from_value(self.0.remove(field)?).ok()
    }

    fn json<T: DeserializeOwned>(&mut self, field: &str) -> Option<T> {
        serde_json::from_str(&self.take::<String>(field)?).ok()
    }

    fn round(&mut self) -> Option<ReviewRound> {
        Some(ReviewRound {
            review_uid: self.take("review")?,
            number: self.take("round")?,
        })
    }

    fn page(&mut self) -> Option<ReviewPage> {
        let after = if self.0.contains_key("after") {
            self.take::<u64>("after")?
        } else {
            0
        };
        Some(match self.take::<String>("page")?.as_str() {
            "threads" => ReviewPage::Threads {
                after: after.try_into().ok()?,
            },
            "replies" => ReviewPage::Replies {
                thread_id: self.take("thread")?,
                after: after.try_into().ok()?,
            },
            "decisions" => ReviewPage::Decisions {
                thread_id: self.take("thread")?,
                after: after.try_into().ok()?,
            },
            "rounds" => ReviewPage::Rounds {
                after: after.try_into().ok()?,
            },
            _ => return None,
        })
    }

    fn action(&mut self, tool: &str) -> Option<Action> {
        Some(match tool {
            "drafts" => Action::List {
                before: if self.0.contains_key("before") {
                    Some(self.take("before")?)
                } else {
                    None
                },
            },
            "reviews" => Action::Reviews {
                before: if self.0.contains_key("before") {
                    Some(self.take("before")?)
                } else {
                    None
                },
            },
            "review" => Action::Review {
                review_uid: self.take("review")?,
                page: self.page()?,
            },
            "create" => Action::Create {
                review: if self.0.contains_key("review") {
                    Some(self.round()?)
                } else {
                    None
                },
                side: self.take("side")?,
                first: self.take("first")?,
                end: self.take("end")?,
                body: self.take("body")?,
                key: self.take("key")?,
            },
            "edit" => Action::Edit {
                message: Message {
                    review_uid: self.take("review")?,
                    message_id: self.take("message")?,
                },
                expected_version: self.take("version")?,
                body: self.take("body")?,
                key: self.take("key")?,
            },
            "reply" => Action::ReplyDraft {
                current: self.round()?,
                thread_id: self.take("thread")?,
                body: self.take("body")?,
                key: self.take("key")?,
            },
            "present" => Action::Present {
                current: self.round()?,
                assignment_epoch: Some(self.take("assignmentEpoch")?),
                key: self.take("key")?,
            },
            "transition" => Action::Transition {
                current: self.round()?,
                assignment_epoch: if self.0.contains_key("assignmentEpoch") {
                    Some(self.take("assignmentEpoch")?)
                } else {
                    None
                },
                thread_id: self.take("thread")?,
                expected_version: self.take("version")?,
                action: match self.take::<String>("action")?.as_str() {
                    "ready" => ThreadAction::Ready,
                    "accept" => ThreadAction::Accept,
                    "resolve" => ThreadAction::Resolve,
                    "reopen" => ThreadAction::Reopen,
                    "return" => ThreadAction::Return {
                        explanation: self.take("explanation")?,
                    },
                    _ => return None,
                },
                key: self.take("key")?,
            },
            "deliveries" => Action::Deliveries {
                publication_id: self.take("publication")?,
            },
            _ => return None,
        })
    }

    fn publish(&mut self) -> Option<Publish> {
        Some(Publish {
            to: if self.0.contains_key("recipients") {
                self.json::<Recipients>("recipients")?.0
            } else {
                Addressees::default()
            },
            code: if self.0.contains_key("file") {
                Some((self.take("file")?, self.take("snapshot")?))
            } else {
                None
            },
            review_uid: self.take("review")?,
            round: self.take("round")?,
            selected: self.json("selected")?,
            key: self.take("key")?,
        })
    }

    fn decode(mut self, tool: &str) -> Option<Ask> {
        if tool == "publish" {
            let publish = self.publish()?;
            return self.0.is_empty().then_some(Ask::Publish(publish));
        }
        let call = match tool {
            "changes" => Intent::Changes,
            "compare" => Intent::Compare(if self.0.contains_key("comparison") {
                Origin::Opened(self.take("comparison")?)
            } else if self.0.contains_key("base") {
                Origin::Base(self.take("base")?)
            } else {
                Origin::Round(self.round()?)
            }),
            "diff" if self.0.contains_key("comparison") => Intent::File {
                comparison: self.take("comparison")?,
                index: self.take("index")?,
            },
            "diff" => Intent::Diff(GitLocalRequest {
                version: self.take("version")?,
                index: self.take("index")?,
                attempt: 1,
                view: match self.take::<String>("view")?.as_str() {
                    "staged" => GitLocalView::Staged,
                    "working" => GitLocalView::Working,
                    _ => return None,
                },
            }),
            "lines" => Intent::Lines {
                file: self.take("file")?,
                side: self.take("side")?,
                first: self.take("first")?,
                end: self.take("end")?,
            },
            "more" => Intent::More {
                cursor: self.take("cursor")?,
            },
            "open" => Intent::Talk {
                review_uid: self.take("review")?,
                slice: Slice::Publication {
                    publication_id: self.take("publication")?,
                },
            },
            "thread" => Intent::Talk {
                review_uid: self.take("review")?,
                slice: Slice::Thread {
                    thread_id: self.take("thread")?,
                },
            },
            "updates" => Intent::Talk {
                review_uid: self.take("review")?,
                slice: Slice::Since(marked(&self.take::<String>("since")?)?),
            },
            "drafts" if self.0.contains_key("review") => Intent::PastDrafts {
                review_uid: self.take("review")?,
            },
            "deliveries" if self.0.contains_key("review") => {
                Intent::Stored(Request::PublicationReceipt {
                    review_uid: self.take("review")?,
                    lookup: if self.0.contains_key("key") {
                        PublicationLookup::Key(self.take("key")?)
                    } else {
                        PublicationLookup::Id {
                            id: self.take("publication")?,
                            after: if self.0.contains_key("after") {
                                Some(self.take("after")?)
                            } else {
                                None
                            },
                        }
                    },
                })
            }
            "discard" => Intent::Stored(Request::DiscardDraft {
                message: Message {
                    review_uid: self.take("review")?,
                    message_id: self.take("message")?,
                },
                expected_version: self.take("version")?,
            }),
            "reply" | "transition" if !self.0.contains_key("file") => {
                let supplied = self.0.contains_key("assignmentEpoch");
                let request = self.action(tool)?.prepare().operation().clone();
                if supplied || !keepdeck_discussions::supports_stored_review(&request) {
                    return None;
                }
                Intent::Stored(request)
            }
            _ => Intent::Review {
                file: self.take("file")?,
                snapshot: if tool == "reviews"
                    || (tool == "drafts" && !self.0.contains_key("before"))
                {
                    None
                } else {
                    Some(self.take("snapshot")?)
                },
                action: {
                    let supplied = self.0.contains_key("assignmentEpoch");
                    let action = self.action(tool)?.prepare();
                    if keepdeck_discussions::implementer(action.operation()).is_some() != supplied {
                        return None;
                    }
                    action
                },
            },
        };
        self.0.is_empty().then(|| call.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn continuing_a_private_draft_page_requires_the_snapshot() {
        let routes = routes();
        let decode = |args: Value| routes["keepdeck_git_drafts"]("pane", false, &args);
        assert!(decode(json!({"file":"f"})).is_some());
        assert!(decode(json!({"file":"f","before":8})).is_none());
        assert!(
            matches!(decode(json!({"file":"f","snapshot":"s","before":8})),
            Some(Ask::Ready(Intent::Review {snapshot: Some(id), action, ..})) if id=="s" &&
                matches!(action.operation(), Request::List { before: Some(8) }))
        );
    }

    #[test]
    fn delivery_lookups_require_one_form_and_only_publication_pages_take_after() {
        let routes = routes();
        let decode = |args: Value| routes["keepdeck_git_deliveries"]("pane", false, &args);
        assert!(matches!(
            decode(json!({"review":"r","publication":"p","after":"p/next"})),
            Some(Ask::Ready(Intent::Stored(Request::PublicationReceipt {
                lookup: PublicationLookup::Id { after: Some(cursor), .. },
                ..
            }))) if cursor == "p/next"
        ));
        assert!(decode(json!({"review":"r","key":"k","after":"p/next"})).is_none());
        assert!(
            decode(json!({"review":"r","publication":"p","file":"f","snapshot":"s"})).is_none()
        );
    }

    #[test]
    fn only_present_and_ready_require_the_published_assignment_epoch() {
        let routes = routes();
        let decode = |tool: &str, args: &Value| routes[tool]("pane-1", false, args);
        let mut args = json!({"file":"f","snapshot":"s","review":"r","round":1,"key":"k"});
        assert!(decode("keepdeck_git_present", &args).is_none());
        args["assignmentEpoch"] = json!("one");
        assert!(
            matches!(decode("keepdeck_git_present",&args),Some(Ask::Ready(Intent::Review{action,..}))
                if keepdeck_discussions::implementer(action.operation()) == Some(("r", Some("one"))))
        );
        args["thread"] = json!("t");
        args["version"] = json!(1);
        args["action"] = json!("ready");
        assert!(decode("keepdeck_git_transition", &args).is_some());
        args["action"] = json!("accept");
        assert!(decode("keepdeck_git_transition", &args).is_none());
        args.as_object_mut().unwrap().remove("assignmentEpoch");
        assert!(decode("keepdeck_git_transition", &args).is_some());
        args["action"] = json!("ready");
        assert!(decode("keepdeck_git_transition", &args).is_none());

        // Only the steps that judge no code go without it. Given code is
        // still checked, and a snapshot alone is not passed over.
        for action in ["resolve", "reopen"] {
            args["action"] = json!(action);
            assert!(matches!(
                decode("keepdeck_git_transition", &args),
                Some(Ask::Ready(Intent::Review {
                    snapshot: Some(_),
                    ..
                }))
            ));
        }
        args.as_object_mut().unwrap().remove("file");
        assert!(decode("keepdeck_git_transition", &args).is_none());
        args.as_object_mut().unwrap().remove("snapshot");
        for (action, stored) in [
            ("resolve", true),
            ("reopen", true),
            ("accept", false),
            ("ready", false),
        ] {
            args["action"] = json!(action);
            let call = decode("keepdeck_git_transition", &args);
            assert_eq!(
                matches!(call, Some(Ask::Ready(Intent::Stored(_)))),
                stored,
                "{action}"
            );
            assert_eq!(call.is_some(), stored, "{action}");
        }
        args["action"] = json!("resolve");
        args["assignmentEpoch"] = json!("one");
        assert!(decode("keepdeck_git_transition", &args).is_none());
    }

    #[test]
    fn native_routes_match_static_tools_and_never_accept_actor_or_scope() {
        let routes = routes();
        let mut page: Vec<_> = include_str!("../../../src/app/mcp/gitTools.ts")
            .lines()
            .filter_map(|line| line.trim().strip_prefix("tool(\""))
            .map(|line| format!("keepdeck_git_{}", line.split('"').next().unwrap()))
            .collect();
        page.sort();
        assert_eq!(routes.keys().cloned().collect::<Vec<_>>(), page);
        let create = |args: &Value| routes["keepdeck_git_create"]("pane-1", false, args);
        let mut args = json!({"file":"f","snapshot":"s","side":"after","first":0,"end":1,"body":"hello","key":"k"});
        assert!(create(&args).is_some());
        for field in [
            "author",
            "workspace",
            "session",
            "team",
            "role",
            "assignmentUuid",
            "cwd",
            "round",
        ] {
            args[field] = json!("fake");
            assert!(create(&args).is_none());
            args.as_object_mut().unwrap().remove(field);
        }
        args["first"] = json!(0.5);
        assert!(create(&args).is_none());
    }
}
