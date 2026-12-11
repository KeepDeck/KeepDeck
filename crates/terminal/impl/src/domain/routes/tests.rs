use super::*;
use crate::domain::terminal::Grid;

fn shows(view: u64, session: u64, cols: u16, rows: u16) -> ViewTerminal {
    ViewTerminal {
        view: ViewId(view),
        session: SessionId(session),
        cols,
        rows,
        input: true,
    }
}

/// View `view` as its terminal is told of it: at `grid`, taking input.
fn at(view: u64, grid: Grid) -> Listed {
    Listed {
        view: ViewId(view),
        grid,
        input: true,
    }
}

const GRID: Grid = Grid { cols: 80, rows: 24 };

/// `event` handled as its handler handles it: the state moves on, and the
/// effects asked for are returned.
fn on(routes: &mut Routes, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(routes, event);
    if let Some(state) = state {
        *routes = state;
    }
    effects
}

/// The routes laid out as `listed` lists, and what each terminal is told.
fn lay(routes: &mut Routes, listed: &[ViewTerminal]) -> Laid {
    match &on(routes, laid_letting_go(listed, &[]))[..] {
        [Effect::Lay(laid)] => laid.clone(),
        other => panic!("one Lay, not {other:?}"),
    }
}

/// The layout of `listed` that lets the views `gone` go.
fn laid_letting_go(listed: &[ViewTerminal], gone: &[u64]) -> Event {
    Event::Laid {
        listed: listed.to_vec(),
        gone: gone.iter().copied().map(ViewId).collect(),
    }
}

#[test]
fn a_view_is_routed_to_the_terminal_it_is_listed_with_first() {
    let mut routes = Routes::default();
    let laid = lay(
        &mut routes,
        &[
            shows(1, 10, 80, 24),
            shows(2, 20, 100, 30),
            shows(1, 20, 40, 12),
            shows(3, 10, 60, 20),
        ],
    );
    assert_eq!(routes.route(ViewId(1)), Some(SessionId(10)));
    assert!(routes.routes(ViewId(1), SessionId(10)));
    assert!(!routes.routes(ViewId(1), SessionId(20)));
    assert_eq!(
        laid,
        BTreeMap::from([
            (
                SessionId(10),
                vec![at(1, GRID), at(3, Grid { cols: 60, rows: 20 })]
            ),
            (
                SessionId(20),
                vec![at(
                    2,
                    Grid {
                        cols: 100,
                        rows: 30
                    }
                )]
            ),
        ]),
        "each terminal's views in order, the second listing of 1 not among them"
    );
}

#[test]
fn a_view_no_layout_lists_keeps_its_route_until_another_takes_it() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10, 80, 24), shows(2, 20, 80, 24)]);
    let laid = lay(&mut routes, &[shows(2, 20, 80, 24)]);
    assert_eq!(
        routes.route(ViewId(1)),
        Some(SessionId(10)),
        "hidden, still 10's"
    );
    assert_eq!(laid.get(&SessionId(10)), None, "10 lists none");
    lay(&mut routes, &[shows(1, 20, 80, 24)]);
    assert_eq!(routes.route(ViewId(1)), Some(SessionId(20)), "moved to 20");
}

#[test]
fn a_forgotten_terminal_and_a_new_page_life_route_nothing() {
    let mut routes = Routes::default();
    lay(
        &mut routes,
        &[
            shows(1, 10, 80, 24),
            shows(2, 20, 80, 24),
            shows(3, 10, 80, 24),
        ],
    );
    assert_eq!(on(&mut routes, Event::Forgot(SessionId(10))), []);
    assert_eq!(routes.route(ViewId(1)), None);
    assert_eq!(routes.route(ViewId(3)), None);
    assert_eq!(routes.route(ViewId(2)), Some(SessionId(20)));
    assert_eq!(on(&mut routes, Event::NewLife), []);
    assert_eq!(routes.route(ViewId(2)), None);
    assert!(!routes.routes(ViewId(2), SessionId(20)));
}

#[test]
fn a_terminals_views_are_kept_as_the_last_layout_listed_them() {
    let mut routes = Routes::default();
    assert_eq!(routes.listed(SessionId(10)), [], "no layout yet");
    let laid = lay(
        &mut routes,
        &[
            shows(1, 10, 80, 24),
            shows(2, 20, 80, 24),
            shows(1, 20, 40, 12),
            shows(3, 10, 60, 20),
        ],
    );
    assert_eq!(
        routes.listed(SessionId(10)),
        laid[&SessionId(10)],
        "kept as handed on"
    );
    assert_eq!(routes.listed(SessionId(20)), [at(2, GRID)]);
    assert_eq!(routes.listed(SessionId(30)), [], "listed with no view");
    lay(&mut routes, &[shows(2, 20, 100, 30)]);
    assert_eq!(
        routes.listed(SessionId(10)),
        [],
        "a layout without 10 lists none of its views, hidden ones included"
    );
    assert_eq!(
        routes.listed(SessionId(20)),
        [at(
            2,
            Grid {
                cols: 100,
                rows: 30
            }
        )],
        "the last layout's size"
    );
}

#[test]
fn a_forgotten_terminal_and_a_new_page_life_list_no_views() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10, 80, 24), shows(2, 20, 80, 24)]);
    on(&mut routes, Event::Forgot(SessionId(10)));
    assert_eq!(routes.listed(SessionId(10)), []);
    assert_eq!(routes.listed(SessionId(20)), [at(2, GRID)]);
    on(&mut routes, Event::NewLife);
    assert_eq!(routes.listed(SessionId(20)), []);
}

#[test]
fn each_view_is_handed_on_taking_input_as_the_layout_says() {
    let mut routes = Routes::default();
    let without = ViewTerminal {
        input: false,
        ..shows(2, 10, 80, 24)
    };
    let laid = lay(&mut routes, &[shows(1, 10, 80, 24), without]);
    assert_eq!(
        laid[&SessionId(10)],
        [
            at(1, GRID),
            Listed {
                input: false,
                ..at(2, GRID)
            }
        ]
    );
    assert_eq!(routes.listed(SessionId(10)), laid[&SessionId(10)]);
}

#[test]
fn a_view_let_go_loses_its_route_and_the_display_lets_go_of_it_if_it_had_one() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10, 80, 24), shows(2, 20, 80, 24)]);
    // View 3 was never laid: every terminal hears it gone, the display
    // never had it.
    let effects = on(
        &mut routes,
        laid_letting_go(&[shows(2, 20, 80, 24)], &[1, 3]),
    );
    assert_eq!(
        effects,
        [
            Effect::Lay(BTreeMap::from([(SessionId(20), vec![at(2, GRID)])])),
            Effect::Gone(vec![ViewId(1), ViewId(3)]),
            Effect::Release(ViewId(1)),
        ]
    );
    assert_eq!(routes.route(ViewId(1)), None);
    assert_eq!(routes.route(ViewId(2)), Some(SessionId(20)));
}

#[test]
fn a_view_only_hidden_keeps_its_route_when_another_is_let_go() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10, 80, 24), shows(2, 10, 80, 24)]);
    // View 2 hidden — a dock tab not shown: laid out no more.
    lay(&mut routes, &[shows(1, 10, 80, 24)]);
    let effects = on(&mut routes, laid_letting_go(&[], &[1]));
    assert_eq!(
        effects,
        [
            Effect::Lay(Laid::new()),
            Effect::Gone(vec![ViewId(1)]),
            Effect::Release(ViewId(1)),
        ],
        "nothing of view 2"
    );
    assert_eq!(routes.route(ViewId(2)), Some(SessionId(10)));
    assert!(!routes.gone(ViewId(2)));
}

#[test]
fn a_view_let_go_is_never_routed_or_listed_again() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10, 80, 24)]);
    // Listed in the very layout that lets it go: the gone wins.
    let effects = on(
        &mut routes,
        laid_letting_go(&[shows(1, 10, 80, 24), shows(2, 10, 80, 24)], &[1]),
    );
    assert_eq!(
        effects[0],
        Effect::Lay(BTreeMap::from([(SessionId(10), vec![at(2, GRID)])]))
    );
    assert_eq!(routes.route(ViewId(1)), None);
    // And in a later one, with another terminal.
    let laid = lay(&mut routes, &[shows(1, 20, 80, 24), shows(2, 10, 80, 24)]);
    assert_eq!(laid, BTreeMap::from([(SessionId(10), vec![at(2, GRID)])]));
    assert_eq!(routes.route(ViewId(1)), None);
    assert_eq!(routes.listed(SessionId(20)), []);
}

#[test]
fn a_view_is_gone_once_let_go_until_a_new_page_life() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10, 80, 24), shows(2, 10, 80, 24)]);
    assert!(!routes.gone(ViewId(4)), "not laid yet is not gone");
    on(
        &mut routes,
        laid_letting_go(&[shows(2, 10, 80, 24)], &[1, 4]),
    );
    assert!(routes.gone(ViewId(1)), "laid, then let go");
    assert!(routes.gone(ViewId(4)), "let go before it was laid");
    assert!(!routes.gone(ViewId(2)));
    assert!(!routes.gone(ViewId(3)));
    on(&mut routes, Event::Forgot(SessionId(10)));
    assert!(routes.gone(ViewId(1)), "its terminal forgotten, still gone");
    on(&mut routes, Event::NewLife);
    assert!(
        !routes.gone(ViewId(1)),
        "a new page life's views are its own"
    );
    assert!(!routes.gone(ViewId(4)));
}

#[test]
fn views_let_go_one_after_another_are_kept_as_runs_not_one_by_one() {
    let mut routes = Routes::default();
    // A thousand views laid and let go one after another, as a log remounts
    // on every switch, around view 500, which stays.
    let stays = shows(500, 10, 80, 24);
    let mut before: Option<u64> = None;
    for view in (1..=1001).filter(|&view| view != 500) {
        let gone: Vec<u64> = before.into_iter().collect();
        on(
            &mut routes,
            laid_letting_go(&[stays, shows(view, 10, 80, 24)], &gone),
        );
        before = Some(view);
    }
    on(&mut routes, laid_letting_go(&[stays], &[1001]));
    assert_eq!(routes.gone, BTreeMap::from([(1, 499), (501, 1001)]));
    assert!((1..=1001).all(|view| routes.gone(ViewId(view)) == (view != 500)));
    // Let go out of order, runs join.
    let mut routes = Routes::default();
    for view in [5, 3, 4, 1] {
        on(&mut routes, laid_letting_go(&[], &[view]));
    }
    assert_eq!(routes.gone, BTreeMap::from([(1, 1), (3, 5)]));
    on(&mut routes, laid_letting_go(&[], &[2]));
    assert_eq!(routes.gone, BTreeMap::from([(1, 5)]));
}
