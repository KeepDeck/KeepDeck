use std::path::Path;

#[test]
fn the_discussions_api_is_pure() {
    let api = keepdeck_purity::read_utility(Path::new(env!("CARGO_MANIFEST_DIR")), &["serde", "ts_rs"]);
    assert!(!api.files.is_empty());
    assert!(api.breaches.is_empty(), "{:?}", api.breaches);
}
