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
