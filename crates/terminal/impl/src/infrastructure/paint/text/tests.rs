use super::*;

#[cfg(target_os = "macos")]
#[test]
fn sf_mono_is_the_face_shaped() {
    let face = crate::infrastructure::macos::fonts::sf_mono();
    let mut fonts = FontSystem::new();
    for file in &face.files {
        fonts.db_mut().load_font_file(file).expect("SF Mono's face");
    }
    let mut shapes = TextShapeCache::new(face.family);

    for (weight, style) in [
        (Weight::NORMAL, Style::Normal),
        (Weight::BOLD, Style::Normal),
        (Weight::NORMAL, Style::Italic),
        (Weight::BOLD, Style::Italic),
    ] {
        let resolved = shapes
            .resolve_face(&mut fonts, weight, style)
            .expect("the family resolves");
        let info = fonts.db().face(resolved.font_id).expect("a loaded face");
        assert!(
            info.families.iter().any(|(name, _)| name == "SF Mono"),
            "{weight:?} {style:?} resolved to {:?}",
            info.families
        );
        assert_eq!((info.weight, info.style), (weight, style));
    }
}
