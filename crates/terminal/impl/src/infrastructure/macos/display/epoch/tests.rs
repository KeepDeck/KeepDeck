use std::time::{Duration, Instant};

use super::*;
use crate::domain::layout::{CssRect, Epoch, Placed, ViewId};
use crate::infrastructure::macos::display::marker::MARKER;
use crate::infrastructure::macos::display::place::Point;

/// CSS (0,0) 28 points down, under a title bar, at scale 2.
fn p1() -> Placement {
    Placement::new(Point { x: 0.0, y: 28.0 }, 2.0)
}

/// A layout of epoch `epoch` showing one view.
fn l(epoch: u64) -> Layout {
    Layout {
        epoch: Epoch(epoch),
        shown: vec![Placed {
            view: ViewId(1),
            rect: CssRect {
                x: 0.0,
                y: 0.0,
                width: 640.0,
                height: 400.0,
            },
            clip: None,
        }],
    }
}

fn placing(layout: Layout, placement: Placement, report: Option<CommitSync>) -> Step {
    Step {
        hide_all: false,
        place: Some((layout, placement)),
        report,
    }
}

fn reporting(report: CommitSync) -> Step {
    Step {
        report: Some(report),
        ..Step::default()
    }
}

/// Epochs placing by the marker, with `applied` placed at P1.
fn exact_with(applied: u64, t: Instant) -> Epochs {
    let mut epochs = Epochs::new(MARKER);
    assert_eq!(epochs.arrive(l(applied), p1(), t), Arrival::Queued);
    assert_eq!(
        epochs.commit(Some(applied as u32 % MARKER.period), p1(), t),
        placing(l(applied), p1(), Some(CommitSync::Exact))
    );
    epochs
}

#[test]
fn a_layout_waits_for_the_commit_that_shows_its_marker() {
    let t = Instant::now();
    let mut epochs = Epochs::new(MARKER);
    assert_eq!(epochs.arrive(l(5), p1(), t), Arrival::Queued);
    assert_eq!(
        epochs.commit(Some(4), p1(), t),
        reporting(CommitSync::Exact),
        "the first find of the page life, before L5's commit"
    );
    assert_eq!(epochs.arrive(l(6), p1(), t), Arrival::Queued);
    assert_eq!(epochs.commit(Some(5), p1(), t), placing(l(5), p1(), None));
}

#[test]
fn skipped_epochs_are_dropped_for_the_newest_the_marker_reached() {
    let t = Instant::now();
    let mut epochs = exact_with(4, t);
    assert_eq!(epochs.arrive(l(5), p1(), t), Arrival::Queued);
    assert_eq!(epochs.arrive(l(6), p1(), t), Arrival::Queued);
    assert_eq!(epochs.commit(Some(6), p1(), t), placing(l(6), p1(), None));
    assert!(epochs.pending.is_empty(), "L5 is not kept");
}

#[test]
fn an_older_layout_never_follows_a_newer() {
    let t = Instant::now();
    let mut epochs = exact_with(6, t);
    assert_eq!(epochs.arrive(l(5), p1(), t), Arrival::Dropped);
    assert_eq!(epochs.arrive(l(6), p1(), t), Arrival::Dropped);
}

#[test]
fn the_marker_wraps_at_its_period() {
    let t = Instant::now();
    let mut epochs = exact_with(127, t);
    assert_eq!(epochs.arrive(l(128), p1(), t), Arrival::Queued);
    assert_eq!(epochs.arrive(l(129), p1(), t), Arrival::Queued);
    assert_eq!(epochs.commit(Some(1), p1(), t), placing(l(129), p1(), None));
}

#[test]
fn a_commit_before_its_layout_places_it_on_arrival() {
    let t = Instant::now();
    let mut epochs = exact_with(6, t);
    assert_eq!(epochs.commit(Some(7), p1(), t), Step::default());
    assert_eq!(
        epochs.arrive(l(7), p1(), t),
        Arrival::Now(placing(l(7), p1(), None))
    );
    assert_eq!(epochs.arrive(l(8), p1(), t), Arrival::Queued);
}

#[test]
fn no_marker_by_the_deadline_falls_back_to_arrival() {
    let t0 = Instant::now();
    let mut epochs = Epochs::new(MARKER);
    assert_eq!(epochs.arrive(l(1), p1(), t0), Arrival::Queued);
    assert_eq!(
        epochs.arrive(l(2), p1(), t0 + Duration::from_millis(50)),
        Arrival::Queued
    );
    assert_eq!(epochs.deadline(), Some(t0 + Duration::from_millis(100)));
    assert_eq!(
        epochs.commit(None, p1(), t0 + Duration::from_millis(99)),
        Step::default()
    );
    assert_eq!(
        epochs.commit(None, p1(), t0 + Duration::from_millis(100)),
        placing(l(2), p1(), Some(CommitSync::OnArrival))
    );
    assert_eq!(epochs.deadline(), None);
    assert_eq!(
        epochs.commit(None, p1(), t0 + Duration::from_millis(116)),
        Step::default(),
        "reported once"
    );
    assert_eq!(
        epochs.arrive(l(3), p1(), t0),
        Arrival::Now(placing(l(3), p1(), None))
    );
}

#[test]
fn a_marker_found_again_restores_exact_once() {
    let t0 = Instant::now();
    let mut epochs = Epochs::new(MARKER);
    epochs.arrive(l(1), p1(), t0);
    epochs.commit(None, p1(), t0 + Duration::from_millis(100));
    assert_eq!(
        epochs.commit(Some(1), p1(), t0),
        reporting(CommitSync::Exact)
    );
    assert_eq!(epochs.commit(Some(1), p1(), t0), Step::default());
    assert_eq!(
        epochs.arrive(l(2), p1(), t0),
        Arrival::Queued,
        "by the marker again"
    );
    assert_eq!(epochs.commit(Some(2), p1(), t0), placing(l(2), p1(), None));
}

#[test]
fn a_lost_marker_hides_everything_and_forgets_pending() {
    let t = Instant::now();
    let mut epochs = exact_with(3, t);
    assert_eq!(epochs.arrive(l(4), p1(), t), Arrival::Queued);
    assert_eq!(
        epochs.commit(None, p1(), t),
        Step {
            hide_all: true,
            place: None,
            report: Some(CommitSync::Lost),
        }
    );
    assert!(epochs.pending.is_empty());
    assert_eq!(epochs.placed(), None);
    assert_eq!(epochs.commit(None, p1(), t), Step::default(), "lost once");
}

#[test]
fn a_marker_refound_in_the_same_page_life_places_the_last_layout() {
    let t = Instant::now();
    let mut epochs = exact_with(3, t);
    epochs.arrive(l(4), p1(), t);
    epochs.commit(None, p1(), t);
    assert_eq!(
        epochs.commit(Some(3), p1(), t),
        placing(l(3), p1(), Some(CommitSync::Exact))
    );
    assert_eq!(epochs.commit(Some(3), p1(), t), Step::default());
}

#[test]
fn connect_starts_a_new_page_life() {
    let t = Instant::now();
    let mut epochs = exact_with(9, t);
    assert_eq!(
        epochs.connect(),
        Step {
            hide_all: true,
            ..Step::default()
        }
    );
    assert_eq!(epochs.arrive(l(1), p1(), t), Arrival::Queued);
    assert_eq!(
        epochs.commit(Some(1), p1(), t),
        placing(l(1), p1(), Some(CommitSync::Exact)),
        "the new life's first find"
    );
}

#[test]
fn nothing_pending_and_nothing_placed_is_idle() {
    let t0 = Instant::now();
    let mut epochs = Epochs::new(MARKER);
    assert!(epochs.idle());
    assert!(!epochs.wants_walk());

    epochs.arrive(l(3), p1(), t0);
    assert!(!epochs.idle());
    assert!(epochs.wants_walk(), "waiting with a layout pending");
    epochs.commit(Some(3), p1(), t0);
    assert!(!epochs.idle());
    assert!(epochs.wants_walk(), "placed: to see the marker vanish");
    epochs.commit(None, p1(), t0);
    assert!(!epochs.idle(), "the lost layout awaits its re-find");
    assert!(epochs.wants_walk(), "the lost layout awaits its re-find");

    epochs.connect();
    assert!(epochs.idle());
    assert!(!epochs.wants_walk());

    epochs.arrive(l(1), p1(), t0);
    epochs.commit(None, p1(), t0 + Duration::from_millis(100));
    assert!(!epochs.wants_walk(), "on arrival, between arrivals");
    epochs.arrive(l(2), p1(), t0);
    assert!(epochs.wants_walk(), "once after an arrival");
    epochs.commit(None, p1(), t0);
    assert!(!epochs.wants_walk(), "the post-arrival walk was done");
}

#[test]
fn a_moved_viewport_places_the_applied_layout_again() {
    let t = Instant::now();
    let mut epochs = exact_with(3, t);
    let p2 = Placement::new(Point { x: 0.0, y: 0.0 }, 2.0);
    assert_eq!(epochs.commit(Some(3), p2, t), placing(l(3), p2, None));
    assert_eq!(epochs.commit(Some(3), p2, t), Step::default());
    let jitter = Placement::new(Point { x: 0.1, y: 0.1 }, 2.0);
    assert_eq!(
        epochs.commit(Some(3), jitter, t),
        Step::default(),
        "a 0.1-point jitter at scale 2 is no move"
    );
}

#[test]
fn a_new_scale_places_the_applied_layout_again() {
    let t = Instant::now();
    let mut epochs = exact_with(3, t);
    let p2 = Placement::new(Point { x: 0.0, y: 28.0 }, 1.0);
    assert_eq!(epochs.commit(Some(3), p2, t), placing(l(3), p2, None));
    assert_eq!(epochs.commit(Some(3), p2, t), Step::default());
}

#[test]
fn on_arrival_a_moved_viewport_places_the_applied_layout_again() {
    let t0 = Instant::now();
    let mut epochs = Epochs::new(MARKER);
    epochs.arrive(l(1), p1(), t0);
    epochs.commit(None, p1(), t0 + Duration::from_millis(100));
    let p2 = Placement::new(Point { x: 0.0, y: 0.0 }, 2.0);
    assert_eq!(epochs.commit(None, p2, t0), placing(l(1), p2, None));
}
