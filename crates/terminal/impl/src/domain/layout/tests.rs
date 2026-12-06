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
    };
    let places = layout.places();
    assert_eq!(places.len(), 2, "one place per view");
    assert_eq!(places[&ViewId(3)], &at(10.0));
    assert_eq!(places[&ViewId(4)], &other);
}
