//! The lifecycle's api crate is pure, as its README says: `keepdeck-purity`
//! reads its whole source, and it names only serde and ts-rs — the derives
//! that describe its models on the wire.

use std::path::Path;

#[test]
fn the_api_names_nothing_but_the_wire_derives() {
    let api =
        keepdeck_purity::read_utility(Path::new(env!("CARGO_MANIFEST_DIR")), &["serde", "ts_rs"]);
    assert_eq!(
        api.dependencies.iter().collect::<Vec<_>>(),
        ["serde", "ts_rs"],
        "serde and ts-rs are its dependencies"
    );
    assert!(
        !api.files.is_empty(),
        "its source was found: {:?}",
        api.files
    );
    assert!(
        api.breaches.is_empty(),
        "the api crate is not pure:\n{}",
        api.breaches.join("\n")
    );
}
