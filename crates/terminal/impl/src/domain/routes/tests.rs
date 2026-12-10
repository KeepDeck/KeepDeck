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
    match &on(routes, Event::Laid(listed.to_vec()))[..] {
        [Effect::Lay(laid)] => laid.clone(),
        other => panic!("one Lay, not {other:?}"),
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
