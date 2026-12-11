use super::*;

#[cfg(target_os = "macos")]
#[test]
fn sf_mono_is_the_face_shaped() {
    // The painter's own shaping, its faces loaded as Painter::new loads them.
    let mut painter = crate::infrastructure::paint::tests::painter();
    let painter = &mut *painter;

    for (weight, style) in [
        (Weight::NORMAL, Style::Normal),
        (Weight::BOLD, Style::Normal),
        (Weight::NORMAL, Style::Italic),
        (Weight::BOLD, Style::Italic),
    ] {
        let resolved = painter
            .shapes
            .resolve_face(&mut painter.fonts, weight, style)
            .expect("the family resolves");
        let info = painter
            .fonts
            .db()
            .face(resolved.font_id)
            .expect("a loaded face");
        assert!(
            info.families.iter().any(|(name, _)| name == "SF Mono"),
            "{weight:?} {style:?} resolved to {:?}",
            info.families
        );
        assert_eq!((info.weight, info.style), (weight, style));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn both_tiers_forget_what_sixty_ticks_that_drew_did_not_shape() {
    use crate::infrastructure::paint::tests::{drawing_tick, painter};
    use crate::infrastructure::paint::Painter;

    let mut painter = painter();
    // The tick another test left open ends first.
    painter.end_tick();
    let (weight, style) = (Weight::NORMAL, Style::Normal);
    let shape = |painter: &mut Painter, cluster: &str, ch: char| {
        let Painter { shapes, fonts, .. } = painter;
        shapes.shape(fonts, cluster, 13.0, 2.0, weight, style);
        assert!(shapes.shape_char(fonts, ch, weight, style).is_some());
    };
    let held = |painter: &Painter, cluster: &str, ch: char| {
        (
            painter.shapes.entries.keys().any(|key| key.text == cluster),
            painter.shapes.char_entries.keys().any(|key| key.ch == ch),
        )
    };
    shape(&mut painter, "o\u{301}", 'b');

    for _ in 0..60 {
        shape(&mut painter, "e\u{301}", 'a');
        drawing_tick(&mut painter);
    }
    for _ in 0..100 {
        painter.end_tick();
    }
    assert_eq!(
        held(&painter, "o\u{301}", 'b'),
        (true, true),
        "sixty drawing ticks unused, and idle ones: kept"
    );
    shape(&mut painter, "e\u{301}", 'a');
    drawing_tick(&mut painter);
    assert_eq!(
        held(&painter, "o\u{301}", 'b'),
        (false, false),
        "sixty-one drawing ticks unused: forgotten"
    );
    assert_eq!(
        held(&painter, "e\u{301}", 'a'),
        (true, true),
        "in use: kept"
    );
}
