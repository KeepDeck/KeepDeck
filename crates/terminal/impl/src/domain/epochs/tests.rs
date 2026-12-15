use super::*;
use crate::domain::layout::{CssRect, Ghost, Placed, ViewId};
use crate::domain::marker::MARKER;
use crate::domain::place::Point;
use keepdeck_fsm::Work;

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
        ghost: None,
        blur: 0.0,
        gone: Vec::new(),
        held: false,
        stage: None,
    }
}

/// `event` handled as the display handles it: the epochs move on, and the
/// effects it asked for are returned. The stage keeps exactly the listed
/// slots when it places a layout, so each placed layout's slots are listed.
fn on(epochs: &mut Epochs, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(epochs, event);
    if let Some(state) = state {
        *epochs = state;
    }
    for effect in &effects {
        if let Effect::Place(layout, _) = effect {
            assert!(
                layout.slots().is_subset(&epochs.listed()),
                "a placed layout's slots are kept"
            );
        }
    }
    effects
}

fn arrive(epochs: &mut Epochs, layout: Layout, placement: Placement) -> Vec<Effect> {
    on(epochs, Event::Arrive { layout, placement })
}

fn commit(epochs: &mut Epochs, marker: Option<u32>, placement: Placement) -> Vec<Effect> {
    on(
        epochs,
        Event::Commit {
            marker,
            placement,
            page_before: false,
        },
    )
}

/// A commit in which the page before still shows.
fn under_the_page_before(epochs: &mut Epochs, marker: Option<u32>) -> Vec<Effect> {
    on(
        epochs,
        Event::Commit {
            marker,
            placement: p1(),
            page_before: true,
        },
    )
}

/// The wait the epochs' timer is for, if any.
fn timer(epochs: &Epochs) -> Option<(Duration, Event)> {
    work(epochs).into_iter().find_map(|work| match work {
        Work::After(delay, event) => Some((delay, event)),
        Work::Run(_) => None,
    })
}

/// The timer's event, come.
fn give_up(epochs: &mut Epochs) -> Vec<Effect> {
    let (_, event) = timer(epochs).expect("a wait for the marker");
    on(epochs, event)
}

fn placing(layout: Layout, placement: Placement) -> Vec<Effect> {
    vec![Effect::Place(layout, placement)]
}

fn placing_and(layout: Layout, placement: Placement, report: CommitSync) -> Vec<Effect> {
    vec![Effect::Place(layout, placement), Effect::Report(report)]
}

/// Epochs placing by the marker, with `applied` placed at P1.
fn exact_with(applied: u64) -> Epochs {
    let mut epochs = Epochs::new(MARKER);
    assert_eq!(arrive(&mut epochs, l(applied), p1()), []);
    assert_eq!(
        commit(&mut epochs, Some(applied as u32 % MARKER.period), p1()),
        placing_and(l(applied), p1(), CommitSync::Exact)
    );
    epochs
}

#[test]
fn a_layout_waits_for_the_commit_that_shows_its_marker() {
    let mut epochs = Epochs::new(MARKER);
    assert_eq!(arrive(&mut epochs, l(5), p1()), [], "it waits");
    assert_eq!(
        commit(&mut epochs, Some(4), p1()),
        [Effect::Report(CommitSync::Exact)],
        "the first find of the page life, before L5's commit"
    );
    assert_eq!(arrive(&mut epochs, l(6), p1()), []);
    assert_eq!(commit(&mut epochs, Some(5), p1()), placing(l(5), p1()));
}

#[test]
fn skipped_epochs_are_dropped_for_the_newest_the_marker_reached() {
    let mut epochs = exact_with(4);
    arrive(&mut epochs, l(5), p1());
    arrive(&mut epochs, l(6), p1());
    assert_eq!(commit(&mut epochs, Some(6), p1()), placing(l(6), p1()));
    assert!(epochs.pending.is_empty(), "L5 is not kept");
}

#[test]
fn an_older_layout_never_follows_a_newer() {
    let mut epochs = exact_with(6);
    let before = epochs.clone();
    assert_eq!(
        update(
            &epochs,
            Event::Arrive {
                layout: l(5),
                placement: p1()
            }
        ),
        stay()
    );
    assert_eq!(arrive(&mut epochs, l(6), p1()), []);
    assert_eq!(epochs, before, "dropped, not kept waiting");
}

#[test]
fn the_marker_wraps_at_its_period() {
    let mut epochs = exact_with(127);
    arrive(&mut epochs, l(128), p1());
    arrive(&mut epochs, l(129), p1());
    assert_eq!(commit(&mut epochs, Some(1), p1()), placing(l(129), p1()));
}

#[test]
fn a_commit_before_its_layout_places_it_on_arrival() {
    let mut epochs = exact_with(6);
    assert_eq!(commit(&mut epochs, Some(7), p1()), []);
    assert_eq!(arrive(&mut epochs, l(7), p1()), placing(l(7), p1()));
    assert_eq!(arrive(&mut epochs, l(8), p1()), [], "L8 waits");
}

#[test]
fn no_marker_by_the_deadline_falls_back_to_arrival() {
    let mut epochs = Epochs::new(MARKER);
    assert_eq!(timer(&epochs), None, "nothing waits");
    arrive(&mut epochs, l(1), p1());
    let first = timer(&epochs).expect("L1 waits for its marker");
    assert_eq!(first.0, GIVE_UP);
    arrive(&mut epochs, l(2), p1());
    assert_eq!(
        timer(&epochs),
        Some(first.clone()),
        "the same wait: it counts from the oldest layout's arrival"
    );
    assert_eq!(commit(&mut epochs, None, p1()), [], "still waiting");

    assert_eq!(
        on(&mut epochs, first.1),
        [Effect::Report(CommitSync::OnArrival)]
    );
    assert_eq!(timer(&epochs), None, "the wait is over");
    assert_eq!(
        commit(&mut epochs, None, p1()),
        placing(l(2), p1()),
        "the newest at the next commit"
    );
    assert_eq!(commit(&mut epochs, None, p1()), [], "reported once");
    assert_eq!(arrive(&mut epochs, l(3), p1()), placing(l(3), p1()));
}

#[test]
fn a_wait_that_ended_otherwise_gives_nothing_up() {
    let mut epochs = Epochs::new(MARKER);
    arrive(&mut epochs, l(1), p1());
    let (_, late) = timer(&epochs).expect("a wait");
    commit(&mut epochs, Some(1), p1());
    assert_eq!(on(&mut epochs, late.clone()), [], "the marker was found");

    let mut epochs = Epochs::new(MARKER);
    arrive(&mut epochs, l(1), p1());
    on(&mut epochs, Event::Connect);
    arrive(&mut epochs, l(1), p1());
    assert_ne!(
        timer(&epochs).map(|(_, event)| event),
        Some(late.clone()),
        "a new page life waits anew"
    );
    assert_eq!(on(&mut epochs, late), [], "the life before's wait");
}

#[test]
fn a_marker_found_again_restores_exact_once() {
    let mut epochs = Epochs::new(MARKER);
    arrive(&mut epochs, l(1), p1());
    give_up(&mut epochs);
    commit(&mut epochs, None, p1());
    assert_eq!(
        commit(&mut epochs, Some(1), p1()),
        [Effect::Report(CommitSync::Exact)]
    );
    assert_eq!(commit(&mut epochs, Some(1), p1()), []);
    assert_eq!(arrive(&mut epochs, l(2), p1()), [], "by the marker again");
    assert_eq!(commit(&mut epochs, Some(2), p1()), placing(l(2), p1()));
}

#[test]
fn a_lost_marker_hides_everything_and_forgets_pending() {
    let mut epochs = exact_with(3);
    arrive(&mut epochs, l(4), p1());
    assert_eq!(
        commit(&mut epochs, None, p1()),
        [Effect::HideAll, Effect::Report(CommitSync::Lost)]
    );
    assert!(epochs.pending.is_empty());
    assert_eq!(epochs.placed(), None);
    assert_eq!(commit(&mut epochs, None, p1()), [], "lost once");
}

#[test]
fn a_marker_refound_in_the_same_page_life_places_the_last_layout() {
    let mut epochs = exact_with(3);
    arrive(&mut epochs, l(4), p1());
    commit(&mut epochs, None, p1());
    assert_eq!(
        commit(&mut epochs, Some(3), p1()),
        placing_and(l(3), p1(), CommitSync::Exact)
    );
    assert_eq!(commit(&mut epochs, Some(3), p1()), []);
}

#[test]
fn connect_starts_a_new_page_life() {
    let mut epochs = Epochs::new(MARKER);
    arrive(&mut epochs, l(9), p1());
    assert_eq!(
        on(&mut epochs, Event::Connect),
        [Effect::HideAll],
        "nothing on the stage: every pane made for a waiting layout goes"
    );
    assert!(epochs.idle());
    assert_eq!(arrive(&mut epochs, l(1), p1()), [], "not dropped: it waits");
    assert_eq!(
        commit(&mut epochs, Some(1), p1()),
        placing_and(l(1), p1(), CommitSync::Exact),
        "the new life's first find"
    );
}

#[test]
fn the_page_before_s_panes_stay_until_the_commit_that_takes_it_away() {
    let mut epochs = exact_with(9);
    assert_eq!(on(&mut epochs, Event::Connect), [], "they stay for now");
    assert!(!epochs.idle(), "each commit looks for the page before");
    assert_eq!(arrive(&mut epochs, l(1), p1()), [], "the new life's waits");
    assert_eq!(
        timer(&epochs),
        None,
        "no marker can show before the new page"
    );
    assert_eq!(under_the_page_before(&mut epochs, None), []);
    assert_eq!(
        commit(&mut epochs, None, p1()),
        [Effect::HideAll],
        "the page before went in this commit, and its panes with it"
    );
    assert!(timer(&epochs).is_some(), "the new life's wait starts now");
    assert_eq!(commit(&mut epochs, None, p1()), [], "once");
}

#[test]
fn a_layout_of_the_new_page_takes_over_the_panes_of_the_page_before() {
    let mut epochs = exact_with(9);
    on(&mut epochs, Event::Connect);
    arrive(&mut epochs, l(1), p1());
    assert_eq!(
        under_the_page_before(&mut epochs, Some(1)),
        placing_and(l(1), p1(), CommitSync::Exact),
        "the new page's marker shows: its layout replaces the panes, none hidden first"
    );
    assert!(!epochs.retiring);
}

#[test]
fn nothing_pending_and_nothing_placed_is_idle() {
    let mut epochs = Epochs::new(MARKER);
    assert!(epochs.idle());
    assert!(!epochs.wants_walk());

    arrive(&mut epochs, l(3), p1());
    assert!(!epochs.idle());
    assert!(epochs.wants_walk(), "waiting with a layout pending");
    commit(&mut epochs, Some(3), p1());
    assert!(!epochs.idle());
    assert!(epochs.wants_walk(), "placed: to see the marker vanish");
    commit(&mut epochs, None, p1());
    assert!(!epochs.idle(), "the lost layout awaits its re-find");
    assert!(epochs.wants_walk(), "the lost layout awaits its re-find");

    on(&mut epochs, Event::Connect);
    assert!(epochs.idle());
    assert!(!epochs.wants_walk());

    arrive(&mut epochs, l(1), p1());
    give_up(&mut epochs);
    commit(&mut epochs, None, p1());
    assert!(!epochs.wants_walk(), "on arrival, between arrivals");
    arrive(&mut epochs, l(2), p1());
    assert!(epochs.wants_walk(), "once after an arrival");
    commit(&mut epochs, None, p1());
    assert!(!epochs.wants_walk(), "the post-arrival walk was done");
}

#[test]
fn a_moved_viewport_places_the_applied_layout_again() {
    let mut epochs = exact_with(3);
    let p2 = Placement::new(Point { x: 0.0, y: 0.0 }, 2.0);
    assert_eq!(commit(&mut epochs, Some(3), p2), placing(l(3), p2));
    assert_eq!(commit(&mut epochs, Some(3), p2), []);
    let jitter = Placement::new(Point { x: 0.1, y: 0.1 }, 2.0);
    assert_eq!(
        commit(&mut epochs, Some(3), jitter),
        [],
        "a 0.1-point jitter at scale 2 is no move"
    );
}

#[test]
fn a_new_scale_places_the_applied_layout_again() {
    let mut epochs = exact_with(3);
    let p2 = Placement::new(Point { x: 0.0, y: 28.0 }, 1.0);
    assert_eq!(commit(&mut epochs, Some(3), p2), placing(l(3), p2));
    assert_eq!(commit(&mut epochs, Some(3), p2), []);
}

#[test]
fn on_arrival_a_moved_viewport_places_the_applied_layout_again() {
    let mut epochs = Epochs::new(MARKER);
    arrive(&mut epochs, l(1), p1());
    give_up(&mut epochs);
    commit(&mut epochs, None, p1());
    let p2 = Placement::new(Point { x: 0.0, y: 0.0 }, 2.0);
    assert_eq!(commit(&mut epochs, None, p2), placing(l(1), p2));
}

#[test]
fn a_rebuilt_painter_makes_every_pane_anew_where_the_stage_has_it() {
    let mut epochs = exact_with(3);
    assert_eq!(
        on(&mut epochs, Event::Rebuilt),
        [Effect::HideAll, Effect::Place(l(3), p1())],
        "every pane goes, and the layout on the stage is placed again"
    );
    assert_eq!(
        update(&epochs, Event::Rebuilt).state,
        None,
        "nothing the epochs know changes"
    );

    commit(&mut epochs, None, p1());
    assert_eq!(
        on(&mut epochs, Event::Rebuilt),
        [Effect::HideAll],
        "a lost layout waits for its marker"
    );
}

#[test]
fn the_listed_slots_are_the_placed_and_the_waiting_layouts_slots() {
    let mut epochs = exact_with(3);
    let mut other = l(4);
    other.shown[0].view = ViewId(2);
    arrive(&mut epochs, other, p1());
    assert_eq!(
        epochs.listed(),
        BTreeSet::from([Slot::Hole(ViewId(1)), Slot::Hole(ViewId(2))])
    );
    commit(&mut epochs, None, p1());
    assert_eq!(epochs.listed(), BTreeSet::new(), "lost: nothing is listed");
}

#[test]
fn the_ghost_of_a_waiting_and_of_the_placed_layout_is_listed() {
    let ghost = Slot::Ghost(ViewId(2));
    let mut epochs = exact_with(3);
    let mut dragging = l(4);
    dragging.ghost = Some(Ghost {
        view: ViewId(2),
        rect: CssRect {
            x: 10.0,
            y: 10.0,
            width: 80.0,
            height: 50.0,
        },
        opacity: 0.6,
    });
    arrive(&mut epochs, dragging.clone(), p1());
    assert!(epochs.listed().contains(&ghost), "waiting");
    assert_eq!(commit(&mut epochs, Some(4), p1()), placing(dragging, p1()));
    assert!(epochs.listed().contains(&ghost), "placed");
    arrive(&mut epochs, l(5), p1());
    assert!(
        epochs.listed().contains(&ghost),
        "placed, a layout without it waiting"
    );
    assert_eq!(commit(&mut epochs, Some(5), p1()), placing(l(5), p1()));
    assert!(!epochs.listed().contains(&ghost), "the drag is over");
}
