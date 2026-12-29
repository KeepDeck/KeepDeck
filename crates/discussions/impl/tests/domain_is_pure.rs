use std::path::Path;

#[test]
fn draft_decisions_are_pure() {
    let domain = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["keepdeck_fsm", "keepdeck_discussions_api"],
    );
    assert!(!domain.files.is_empty());
    assert!(domain.breaches.is_empty(), "{:?}", domain.breaches);
}
