use super::*;
use crate::domain::support::{blocks, board, in_status, lead, task, under};
use crate::domain::model::TaskStatus;
use std::collections::BTreeSet;

#[test]
fn repeated_release_preserves_every_status_and_the_graph() {
    for status in TaskStatus::ALL {
        let work = Task { assignee: Some("impl-1".into()), ..in_status("task-2", status) };
        let mut b = board(vec![task("task-1"), work, task("task-3")],
            vec![under("task-2", "task-1"), blocks("task-2", "task-3")]);
        let before = b.clone();
        let none = BTreeSet::<String>::new();
        assert!(b.reconcile_assignments(&none, 3_000));
        assert!(!b.reconcile_assignments(&none, 4_000));
        let work = b.find("task-2").unwrap();
        assert_eq!((work.status, work.assignment_v, &work.team_id, &work.assignee), (status, 1, &None, &None));
        assert_eq!(work.log.len(), 2);
        assert!(work.log.iter().all(|l| l.system && l.at == 3_000));
        assert_eq!(work.log[1].was.as_deref(), Some("team-1"));
        assert_eq!(b.next_id(), before.next_id());
        assert_eq!(b.relations(), before.relations());
    }
}

#[test]
fn returning_to_the_same_team_preserves_stale_edit_checks() {
    let mut work = task("task-1");
    assign(&mut work, None, Some(&lead()), 2_000);
    assign(&mut work, Some("team-1".into()), Some(&lead()), 3_000);
    assert_eq!(version(&lead(), &work, None), Ok(()));
    assert!(matches!(version(&lead(), &work, Some(0)), Err(TaskRefusal::AssignmentChanged { .. })));
    assert_eq!(version(&Actor::User, &work, None), Err(TaskRefusal::VersionRequired));
    assert_eq!(version(&Actor::User, &work, Some(0)), Err(TaskRefusal::AssignmentChanged { team_id: Some("team-1".into()), assignment_v: 2 }));
    assert_eq!(version(&Actor::User, &work, Some(2)), Ok(()));
}
