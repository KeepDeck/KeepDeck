use std::path::Path;

#[test]
fn the_domain_only_names_pure_dependencies() {
    let source = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        // imara_diff compares borrowed lines in memory, with no file access.
        &[
            "imara_diff",
            // Only the value types and pure quotation matching live in this API.
            "keepdeck_discussions_api",
            "keepdeck_fsm",
            "keepdeck_lifecycle_api",
            "serde",
            "ts_rs",
        ],
    );
    assert!(!source.files.is_empty());
    assert!(source.breaches.is_empty(), "{}", source.breaches.join("\n"));
}
