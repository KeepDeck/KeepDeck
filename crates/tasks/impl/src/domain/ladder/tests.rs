use super::*;

use MoveKind::{Accept, Block, Cancel, HandIn, Park, Queue, Reopen, SendBack, Start, TakeBack, Unblock};

/// What each move is, from the row's status to the column's, both in ladder
/// order, made by another than the task's holder.
const KINDS: [[Option<MoveKind>; 7]; 7] = [
    // to backlog, todo, in-progress, blocked, review, done, cancelled
    [None, Some(Queue), Some(Start), Some(Block), Some(HandIn), Some(Accept), Some(Cancel)],
    [Some(Park), None, Some(Start), Some(Block), Some(HandIn), Some(Accept), Some(Cancel)],
    [Some(Park), Some(Queue), None, Some(Block), Some(HandIn), Some(Accept), Some(Cancel)],
    [Some(Park), Some(Queue), Some(Unblock), None, Some(HandIn), Some(Accept), Some(Cancel)],
    [Some(Park), Some(SendBack), Some(SendBack), Some(Block), None, Some(Accept), Some(Cancel)],
    [Some(Reopen), Some(Reopen), Some(Reopen), Some(Reopen), Some(Reopen), None, Some(Cancel)],
    [Some(Reopen), Some(Reopen), Some(Reopen), Some(Reopen), Some(Reopen), Some(Accept), None],
];

#[test]
fn every_move_has_its_kind_and_only_one_out_of_review_asks_whose_it_was() {
    for (from, row) in TaskStatus::ALL.into_iter().zip(KINDS) {
        for (to, kind) in TaskStatus::ALL.into_iter().zip(row) {
            let Some(kind) = kind else {
                assert_eq!(from, to);
                continue;
            };
            assert_eq!(move_kind(from, to, false), kind, "{from:?} to {to:?}");
            let own = if kind == SendBack { TakeBack } else { kind };
            assert_eq!(move_kind(from, to, true), own, "{from:?} to {to:?} by its holder");
        }
    }
}
