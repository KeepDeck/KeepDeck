//! Who asks a door that judges its caller — one type for every such door,
//! so the page says who asks the same way to each.

use keepdeck_roles::domain::roster::Seat;
use serde::Deserialize;
use ts_rs::TS;

/// Who asks a door that judges its caller, as the page names it: the
/// person, or an agent by its seat on its team. What an agent may do is the
/// role catalog's to say, never the page's: the page tells where the agent
/// sits, and the glue asks the catalog what the role there grants.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "shell/")]
pub enum Asker {
    User,
    #[serde(rename_all = "camelCase")]
    Agent { seat: Seat, team_id: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_named_by_its_seat_and_team_and_the_person_by_nothing_else() {
        let agent: Asker = serde_json::from_value(serde_json::json!({ "kind": "agent", "seat": { "address": "lead", "roleId": "chief" }, "teamId": "team-1" })).unwrap();
        assert_eq!(agent, Asker::Agent { seat: Seat { address: "lead".into(), role_id: Some("chief".into()) }, team_id: "team-1".into() });
        assert_eq!(serde_json::from_value::<Asker>(serde_json::json!({ "kind": "user" })).unwrap(), Asker::User);
        assert!(serde_json::from_value::<Asker>(serde_json::json!({ "kind": "agent", "role": "lead", "standing": "leads", "teamId": "team-1" })).is_err(), "a standing is no longer the page's to say");
    }
}
