//! What the tasks' tests build from: the lifecycle's states driven by hand,
//! and a board's first write as the page makes it.

use keepdeck_lifecycle::domain::dir::Dir;
use keepdeck_lifecycle::domain::ids::{AskId, TeamId, WorkspaceId};
use keepdeck_lifecycle::domain::machine::{update, Event, Load, State};
use keepdeck_lifecycle::domain::world::{DeckFacts, TeamAtFacts, TeamFacts, WorkspaceFacts};
use keepdeck_tasks::infrastructure::store::{BoardChange, ChangeSet, TaskWrite};

/// The deck: `ws-a` with team-1 and team-2, `ws-b` with team-x.
pub fn deck() -> DeckFacts {
    let workspace = |id: &str, teams: &[&str]| WorkspaceFacts {
        mark: None,
        id: WorkspaceId(id.into()),
        name: id.into(),
        folders: vec![crate::lifecycle::testing::folder("root", &format!("/{id}"))],
        worktree_base: None,
        archived: false,
        archiving: false,
        teams: teams
            .iter()
            .map(|team| TeamFacts { common: None, id: TeamId((*team).into()), at: TeamAtFacts::Attached { cwd: Dir::new(&format!("/{id}/{team}")), branch: None } })
            .collect(),
        panes: vec![],
    };
    DeckFacts { workspaces: vec![workspace("ws-a", &["team-1", "team-2"]), workspace("ws-b", &["team-x"])] }
}

/// The lifecycle past its handshake, the deck loaded whole.
pub fn booted() -> State {
    let started = State::start(Vec::new());
    update(&started, Event::Handshake { ask: AskId(1), deck: deck(), load: Load::Loaded, starts: None }).state.expect("booted")
}

/// The first write of `workspace`'s board: one task, `task-1`, of `team`.
pub fn new_board(request: &str, workspace: &str, team: Option<&str>) -> ChangeSet {
    let task = TaskWrite {
        uid: format!("u-{request}"),
        board_pos: 0,
        team_id: team.map(str::to_owned),
        assignment_v: 0,
        title: "t".into(),
        body: String::new(),
        body_v: 1,
        kind: "task".into(),
        status: "todo".into(),
        priority: "normal".into(),
        assignee: None,
        author: "lead".into(),
        author_team_id: team.map(str::to_owned),
        created: 1,
        updated: 1,
        key: Some("task-1".into()),
        labels: None,
        artifacts: None,
        comments: vec![],
        log: vec![],
        briefs: vec![],
    };
    ChangeSet {
        request_id: request.into(),
        board: BoardChange {
            board: format!("b-{workspace}"),
            workspace: workspace.into(),
            expected_rev: 0,
            next_id: 2,
            tasks: vec![task],
            removed: vec![],
            relations_put: vec![],
            relations_removed: vec![],
        },
    }
}
