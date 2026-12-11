use super::*;

#[test]
fn a_layout_the_page_wrote_reads() {
    let wire = r#"{"epoch":7,"shown":[{"view":3,"rect":{"x":0,"y":40,"width":640,"height":400},"clip":null}]}"#;
    let layout: Layout = serde_json::from_str(wire).expect("the page's layout reads");
    assert_eq!(
        layout,
        Layout {
            epoch: Epoch(7),
            shown: vec![Placed {
                view: ViewId(3),
                rect: CssRect {
                    x: 0.0,
                    y: 40.0,
                    width: 640.0,
                    height: 400.0
                },
                clip: None,
            }],
            ghost: None,
            blur: 0.0,
            gone: Vec::new(),
        }
    );

    let clipped = r#"{"epoch":8,"shown":[{"view":3,"rect":{"x":0,"y":40,"width":640,"height":400},"clip":{"x":0,"y":50,"width":640,"height":300}}]}"#;
    let layout: Layout = serde_json::from_str(clipped).expect("a clipped layout reads");
    assert_eq!(
        layout.shown[0].clip,
        Some(CssRect {
            x: 0.0,
            y: 50.0,
            width: 640.0,
            height: 300.0
        })
    );
}

#[test]
fn a_view_listed_twice_is_placed_where_it_is_listed_first() {
    let at = |x| Placed {
        view: ViewId(3),
        rect: CssRect {
            x,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        },
        clip: None,
    };
    let other = Placed {
        view: ViewId(4),
        ..at(200.0)
    };
    let layout = Layout {
        epoch: Epoch(1),
        shown: vec![at(10.0), other.clone(), at(90.0)],
        ghost: None,
        blur: 0.0,
        gone: Vec::new(),
    };
    assert_eq!(
        layout.shows(Slot::Hole(ViewId(3))),
        Some(Shown::Hole(&at(10.0)))
    );
    assert_eq!(
        layout.shows(Slot::Hole(ViewId(4))),
        Some(Shown::Hole(&other))
    );
    assert_eq!(layout.slots().len(), 2, "one hole per view");
}

#[test]
fn a_layout_written_before_blur_and_the_ghost_still_reads() {
    let wire = r#"{"epoch":3,"shown":[{"view":1,"rect":{"x":0,"y":0,"width":10,"height":10},"clip":null}]}"#;
    let layout: Layout = serde_json::from_str(wire).expect("an older layout reads");
    assert_eq!(layout.blur, 0.0, "sharp");
    assert_eq!(layout.ghost, None, "nothing dragged");
}

#[test]
fn a_layout_written_without_the_views_let_go_lets_none_go() {
    let wire = r#"{"epoch":3,"shown":[],"ghost":null,"blur":0}"#;
    let layout: Layout = serde_json::from_str(wire).expect("an older layout reads");
    assert_eq!(layout.gone, [], "none let go");
    let wire = r#"{"epoch":4,"shown":[],"ghost":null,"blur":0,"gone":[2,5]}"#;
    let layout: Layout = serde_json::from_str(wire).expect("a layout letting views go reads");
    assert_eq!(layout.gone, [ViewId(2), ViewId(5)]);
}

#[test]
fn a_layout_reads_its_blur_and_its_ghost() {
    let wire = r#"{"epoch":3,"shown":[
        {"view":1,"rect":{"x":0,"y":0,"width":10,"height":10},"clip":null},
        {"view":2,"rect":{"x":20,"y":0,"width":10,"height":10},"clip":null}],
        "ghost":{"view":2,"rect":{"x":5,"y":6,"width":70,"height":40},"opacity":0.6},
        "blur":2}"#;
    let layout: Layout = serde_json::from_str(wire).expect("a layout with blur and a ghost reads");
    assert_eq!(layout.blur, 2.0);
    assert_eq!(
        layout.ghost,
        Some(Ghost {
            view: ViewId(2),
            rect: CssRect {
                x: 5.0,
                y: 6.0,
                width: 70.0,
                height: 40.0
            },
            opacity: 0.6,
        })
    );
}

#[test]
fn only_a_blur_above_zero_blurs() {
    let blurred = |blur| Layout {
        epoch: Epoch(1),
        shown: Vec::new(),
        ghost: None,
        blur,
        gone: Vec::new(),
    };
    assert_eq!(blurred(0.0).blurred(), None);
    assert_eq!(blurred(-1.0).blurred(), None);
    assert_eq!(blurred(2.0).blurred(), Some(2.0));
}

#[test]
fn a_layout_s_slots_are_its_holes_and_its_ghost_s() {
    let placed = |view| Placed {
        view: ViewId(view),
        rect: CssRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        },
        clip: None,
    };
    let ghost = |view| Ghost {
        view: ViewId(view),
        rect: CssRect {
            x: 0.0,
            y: 0.0,
            width: 8.0,
            height: 5.0,
        },
        opacity: 1.0,
    };
    let mut layout = Layout {
        epoch: Epoch(1),
        shown: vec![placed(1), placed(2), placed(1)],
        ghost: Some(ghost(2)),
        blur: 0.0,
        gone: Vec::new(),
    };
    assert_eq!(
        layout.slots(),
        BTreeSet::from([
            Slot::Hole(ViewId(1)),
            Slot::Hole(ViewId(2)),
            Slot::Ghost(ViewId(2))
        ])
    );
    assert_eq!(
        layout.shows(Slot::Ghost(ViewId(2))),
        Some(Shown::Ghost(&ghost(2)))
    );
    assert_eq!(layout.shows(Slot::Ghost(ViewId(1))), None, "not dragged");
    layout.ghost = Some(ghost(3));
    let slots = layout.slots();
    assert!(
        slots.contains(&Slot::Ghost(ViewId(3))),
        "a ghost need not be listed"
    );
    assert!(!slots.contains(&Slot::Hole(ViewId(3))), "nor is it a hole");
    assert_eq!(layout.shows(Slot::Hole(ViewId(3))), None);
    layout.ghost = None;
    assert_eq!(
        layout.slots(),
        BTreeSet::from([Slot::Hole(ViewId(1)), Slot::Hole(ViewId(2))])
    );
}

#[test]
fn a_view_s_terminal_reads_as_the_page_writes_it() {
    let read: ViewTerminal =
        serde_json::from_str(r#"{"view":4,"session":17,"cols":120,"rows":40,"input":false}"#)
            .expect("the page's row");
    assert_eq!(
        read,
        ViewTerminal {
            view: ViewId(4),
            session: SessionId(17),
            cols: 120,
            rows: 40,
            input: false,
        }
    );
    assert_eq!(
        read.grid(),
        Grid {
            cols: 120,
            rows: 40
        }
    );
    assert_eq!(
        read.listed(),
        Listed {
            view: ViewId(4),
            grid: read.grid(),
            input: false,
        }
    );
}

#[test]
fn a_view_written_before_its_input_takes_input() {
    let read: ViewTerminal =
        serde_json::from_str(r#"{"view":4,"session":17,"cols":120,"rows":40}"#)
            .expect("an older row");
    assert!(read.input, "every view took input then");
}
