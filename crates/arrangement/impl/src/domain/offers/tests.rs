use keepdeck_lifecycle_api::PaneId;

use super::{even_grid, lead_around, offers, undo_step, Offer, Offers};
use crate::domain::machine::Refusal;
use crate::domain::reconcile::Member;
use crate::domain::shape::tests::{leaf, split};
use crate::domain::shape::{Axis, Change, Kept, Shape, Step};

/// `n` members, panes 1 to `n` in the deck's order; `lead` the one at the
/// head, if any.
fn team(n: u64, lead: Option<u64>) -> Vec<Member> {
    (1..=n)
        .map(|id| Member {
            pane: PaneId(id),
            lead: Some(id) == lead,
        })
        .collect()
}

fn arranged() -> Shape {
    Shape::Custom(split(Axis::Across, vec![(3.0, leaf(1)), (2.0, leaf(2))]))
}

fn refused(refusal: Refusal) -> Offer {
    Offer::Refused { refusal }
}

#[test]
fn the_even_grid_is_offered_to_an_arrangement_and_refused_to_the_even_grid_and_an_unreadable_row() {
    assert_eq!(even_grid(&arranged()), Ok(()));
    assert_eq!(even_grid(&Shape::Even), Err(Refusal::AlreadyEven));
    assert_eq!(
        even_grid(&Shape::Unreadable(Kept("{}".into()))),
        Err(Refusal::AlreadyEven),
        "it lays as the even grid, with no mark"
    );
}

#[test]
fn lead_others_lays_two_to_seven_members_around_the_lead() {
    for n in 2..=7 {
        assert_eq!(lead_around(&team(n, Some(2))), Ok(PaneId(2)), "{n}");
    }
}

#[test]
fn lead_others_refuses_fewer_than_two_too_few_and_more_than_seven_too_many_each_with_its_bound() {
    assert_eq!(
        lead_around(&team(0, None)),
        Err(Refusal::TooFew { least: 2 })
    );
    assert_eq!(
        lead_around(&team(1, Some(1))),
        Err(Refusal::TooFew { least: 2 })
    );
    // Every member counts, those the stage hides too: the members are the
    // deck's, and the shape holds a place for each.
    assert_eq!(
        lead_around(&team(8, Some(1))),
        Err(Refusal::TooMany { most: 7 })
    );
}

#[test]
fn lead_others_refuses_a_team_with_no_lead_no_lead() {
    for n in 2..=7 {
        assert_eq!(lead_around(&team(n, None)), Err(Refusal::NoLead), "{n}");
    }
}

#[test]
fn too_few_and_too_many_come_before_no_lead() {
    assert_eq!(
        lead_around(&team(1, None)),
        Err(Refusal::TooFew { least: 2 })
    );
    assert_eq!(
        lead_around(&team(8, None)),
        Err(Refusal::TooMany { most: 7 })
    );
}

#[test]
fn undo_is_offered_while_the_team_has_a_step() {
    let shaped = Step::Shape {
        before: Shape::Even,
        by: Change::EvenGrid,
    };
    let minimized = Step::Minimized(vec![PaneId(2)]);
    assert_eq!(undo_step(Some(&shaped)), Ok(&shaped));
    assert_eq!(undo_step(Some(&minimized)), Ok(&minimized));
    assert_eq!(undo_step(None), Err(Refusal::NothingToUndo));
}

#[test]
fn a_team_s_offers_are_each_item_s_answer() {
    let step = Step::Minimized(vec![PaneId(2)]);
    assert_eq!(
        offers(&arranged(), &team(3, Some(1)), Some(&step)),
        Offers {
            even: Offer::Open,
            lead_others: Offer::Open,
            undo: Offer::Open,
        }
    );
    assert_eq!(
        offers(&Shape::Even, &team(3, None), None),
        Offers {
            even: refused(Refusal::AlreadyEven),
            lead_others: refused(Refusal::NoLead),
            undo: refused(Refusal::NothingToUndo),
        }
    );
    assert_eq!(
        offers(&Shape::Even, &team(1, Some(1)), None).lead_others,
        refused(Refusal::TooFew { least: 2 })
    );
    assert_eq!(
        offers(&Shape::Even, &team(8, Some(1)), None).lead_others,
        refused(Refusal::TooMany { most: 7 })
    );
}
