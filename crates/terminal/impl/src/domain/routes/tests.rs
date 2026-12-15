use super::*;
use keepdeck_terminal_api::HoleForm;

/// View `view` showing `session`'s terminal in a hole with no form,
/// taking input.
fn shows(view: u64, session: u64) -> ViewTerminal {
    ViewTerminal {
        view: ViewId(view),
        session: SessionId(session),
        form: None,
        input: true,
    }
}

/// The box of view `view`'s hole: each view's its own.
fn rect(view: u64) -> CssRect {
    CssRect {
        x: 0.0,
        y: 0.0,
        width: 100.0 * view as f64,
        height: 10.0 * view as f64,
    }
}

/// View `view` as its terminal is told of it: counted from its hole's box,
/// taking input.
fn at(view: u64) -> Listed {
    let CssRect { width, height, .. } = rect(view);
    Listed {
        view: ViewId(view),
        measure: Measure::Rect { width, height },
        input: true,
    }
}

/// `event` handled as its handler handles it: the state moves on, and the
/// effects asked for are returned.
fn on(routes: &mut Routes, event: Event) -> Vec<Effect> {
    let Next { state, effects } = update(routes, event);
    if let Some(state) = state {
        *routes = state;
    }
    effects
}

/// What each terminal is told of `event`, a layout that lets none go.
fn told(routes: &mut Routes, event: Event) -> Laid {
    match &on(routes, event)[..] {
        [Effect::Lay(laid)] => laid.clone(),
        other => panic!("one Lay, not {other:?}"),
    }
}

/// The routes laid out as `listed` lists, and what each terminal is told.
fn lay(routes: &mut Routes, listed: &[ViewTerminal]) -> Laid {
    told(routes, laid_letting_go(listed, &[]))
}

/// The holes of `listed`, each view in its own, on a page with no stage.
fn holes(listed: &[ViewTerminal]) -> Vec<Placed> {
    listed
        .iter()
        .map(|each| Placed {
            view: each.view,
            rect: rect(each.view.0),
            clip: None,
        })
        .collect()
}

/// The layout of `listed`, each view in its own hole on a page with no
/// stage, that lets the views `gone` go.
fn laid_letting_go(listed: &[ViewTerminal], gone: &[u64]) -> Event {
    Event::Laid {
        listed: listed.to_vec(),
        shown: holes(listed),
        stage: None,
        gone: gone.iter().copied().map(ViewId).collect(),
    }
}

#[test]
fn a_view_is_routed_to_the_terminal_it_is_listed_with_first() {
    let mut routes = Routes::default();
    let laid = lay(
        &mut routes,
        &[shows(1, 10), shows(2, 20), shows(1, 20), shows(3, 10)],
    );
    assert_eq!(routes.route(ViewId(1)), Some(SessionId(10)));
    assert!(routes.routes(ViewId(1), SessionId(10)));
    assert!(!routes.routes(ViewId(1), SessionId(20)));
    assert_eq!(
        laid,
        BTreeMap::from([
            (SessionId(10), vec![at(1), at(3)]),
            (SessionId(20), vec![at(2)]),
        ]),
        "each terminal's views in order, the second listing of 1 not among them"
    );
}

#[test]
fn a_view_no_layout_lists_keeps_its_route_until_another_takes_it() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10), shows(2, 20)]);
    let laid = lay(&mut routes, &[shows(2, 20)]);
    assert_eq!(
        routes.route(ViewId(1)),
        Some(SessionId(10)),
        "hidden, still 10's"
    );
    assert_eq!(laid.get(&SessionId(10)), None, "10 lists none");
    lay(&mut routes, &[shows(1, 20)]);
    assert_eq!(routes.route(ViewId(1)), Some(SessionId(20)), "moved to 20");
}

#[test]
fn a_forgotten_terminal_and_a_new_page_life_route_nothing() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10), shows(2, 20), shows(3, 10)]);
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
        &[shows(1, 10), shows(2, 20), shows(1, 20), shows(3, 10)],
    );
    assert_eq!(
        routes.listed(SessionId(10)),
        laid[&SessionId(10)],
        "kept as handed on"
    );
    assert_eq!(routes.listed(SessionId(20)), [at(2)]);
    assert_eq!(routes.listed(SessionId(30)), [], "listed with no view");
    let wider = Placed {
        rect: CssRect {
            width: 640.0,
            ..rect(2)
        },
        ..holes(&[shows(2, 20)])[0]
    };
    told(
        &mut routes,
        Event::Laid {
            listed: vec![shows(2, 20)],
            shown: vec![wider],
            stage: None,
            gone: Vec::new(),
        },
    );
    assert_eq!(
        routes.listed(SessionId(10)),
        [],
        "a layout without 10 lists none of its views, hidden ones included"
    );
    assert_eq!(
        routes.listed(SessionId(20)),
        [Listed {
            measure: Measure::Rect {
                width: 640.0,
                height: rect(2).height
            },
            ..at(2)
        }],
        "the last layout's hole"
    );
}

#[test]
fn a_forgotten_terminal_and_a_new_page_life_list_no_views() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10), shows(2, 20)]);
    on(&mut routes, Event::Forgot(SessionId(10)));
    assert_eq!(routes.listed(SessionId(10)), []);
    assert_eq!(routes.listed(SessionId(20)), [at(2)]);
    on(&mut routes, Event::NewLife);
    assert_eq!(routes.listed(SessionId(20)), []);
}

#[test]
fn each_view_is_handed_on_taking_input_as_the_layout_says() {
    let mut routes = Routes::default();
    let without = ViewTerminal {
        input: false,
        ..shows(2, 10)
    };
    let laid = lay(&mut routes, &[shows(1, 10), without]);
    assert_eq!(
        laid[&SessionId(10)],
        [
            at(1),
            Listed {
                input: false,
                ..at(2)
            }
        ]
    );
    assert_eq!(routes.listed(SessionId(10)), laid[&SessionId(10)]);
}

#[test]
fn a_tile_s_view_is_counted_by_its_form_at_the_stage_s_area_and_any_other_by_its_box() {
    let form = HoleForm {
        width_of: 0.5,
        width_px: -4.0,
        height_of: 1.0,
        height_px: -32.0,
    };
    let area = StageArea {
        width: 1200.0,
        height: 800.0,
    };
    let tile = ViewTerminal {
        form: Some(form),
        ..shows(1, 10)
    };
    let laid_on = |stage| Event::Laid {
        listed: vec![tile, shows(2, 10)],
        shown: holes(&[tile, shows(2, 10)]),
        stage,
        gone: Vec::new(),
    };
    let mut routes = Routes::default();
    assert_eq!(
        told(&mut routes, laid_on(Some(area)))[&SessionId(10)],
        [
            Listed {
                measure: Measure::Form { form, area },
                ..at(1)
            },
            at(2)
        ],
        "the tile by its form at the area, the other by its box"
    );
    assert_eq!(
        told(&mut routes, laid_on(None))[&SessionId(10)],
        [at(1), at(2)],
        "no area to count a form at: by its box"
    );
}

#[test]
fn a_view_with_no_hole_in_the_layout_is_listed_to_none() {
    let mut routes = Routes::default();
    let laid = told(
        &mut routes,
        Event::Laid {
            listed: vec![shows(1, 10), shows(2, 10)],
            shown: holes(&[shows(2, 10)]),
            stage: None,
            gone: Vec::new(),
        },
    );
    assert_eq!(laid, BTreeMap::from([(SessionId(10), vec![at(2)])]));
    assert_eq!(routes.listed(SessionId(10)), [at(2)]);
    assert_eq!(
        routes.route(ViewId(1)),
        Some(SessionId(10)),
        "routed to the terminal it is listed with"
    );
}

#[test]
fn a_view_let_go_loses_its_route_and_the_display_forgets_it_if_it_had_one() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10), shows(2, 20)]);
    // View 3 was never laid: every terminal hears it gone, the display
    // never had it.
    let effects = on(&mut routes, laid_letting_go(&[shows(2, 20)], &[1, 3]));
    assert_eq!(
        effects,
        [
            Effect::Lay(BTreeMap::from([(SessionId(20), vec![at(2)])])),
            Effect::Gone(vec![ViewId(1), ViewId(3)]),
            Effect::Forget(ViewId(1)),
        ]
    );
    assert_eq!(routes.route(ViewId(1)), None);
    assert_eq!(routes.route(ViewId(2)), Some(SessionId(20)));
}

#[test]
fn a_view_only_hidden_keeps_its_route_when_another_is_let_go() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10), shows(2, 10)]);
    // View 2 hidden — a dock tab not shown: laid out no more.
    lay(&mut routes, &[shows(1, 10)]);
    let effects = on(&mut routes, laid_letting_go(&[], &[1]));
    assert_eq!(
        effects,
        [
            Effect::Lay(Laid::new()),
            Effect::Gone(vec![ViewId(1)]),
            Effect::Forget(ViewId(1)),
        ],
        "nothing of view 2"
    );
    assert_eq!(routes.route(ViewId(2)), Some(SessionId(10)));
    assert!(!routes.gone(ViewId(2)));
}

#[test]
fn a_view_let_go_is_never_routed_or_listed_again() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10)]);
    // Listed in the very layout that lets it go: the gone wins.
    let effects = on(
        &mut routes,
        laid_letting_go(&[shows(1, 10), shows(2, 10)], &[1]),
    );
    assert_eq!(
        effects[0],
        Effect::Lay(BTreeMap::from([(SessionId(10), vec![at(2)])]))
    );
    assert_eq!(routes.route(ViewId(1)), None);
    // And in a later one, with another terminal.
    let laid = lay(&mut routes, &[shows(1, 20), shows(2, 10)]);
    assert_eq!(laid, BTreeMap::from([(SessionId(10), vec![at(2)])]));
    assert_eq!(routes.route(ViewId(1)), None);
    assert_eq!(routes.listed(SessionId(20)), []);
}

#[test]
fn a_view_is_gone_once_let_go_until_a_new_page_life() {
    let mut routes = Routes::default();
    lay(&mut routes, &[shows(1, 10), shows(2, 10)]);
    assert!(!routes.gone(ViewId(4)), "not laid yet is not gone");
    on(&mut routes, laid_letting_go(&[shows(2, 10)], &[1, 4]));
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
    let stays = shows(500, 10);
    let mut before: Option<u64> = None;
    for view in (1..=1001).filter(|&view| view != 500) {
        let gone: Vec<u64> = before.into_iter().collect();
        on(
            &mut routes,
            laid_letting_go(&[stays, shows(view, 10)], &gone),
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
