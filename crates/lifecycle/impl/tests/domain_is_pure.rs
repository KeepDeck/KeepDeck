//! The domain is pure, as `keepdeck-purity` reads a domain's source: it
//! names only the framework it writes machines against, the lifecycle's own
//! api crate, pure persistent collections and the derives describing its types on the
//! wire.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(Path::new(env!("CARGO_MANIFEST_DIR")), &["keepdeck_fsm", "keepdeck_lifecycle_api", "rpds", "serde", "serde_json", "ts_rs"]);
    assert!(domain.dependencies.contains("keepdeck_fsm"), "the manifest's dependencies were read: {:?}", domain.dependencies);
    assert!(domain.files.len() > 10, "the domain's files were found: {:?}", domain.files);
    assert!(domain.breaches.is_empty(), "the domain is not pure:\n{}", domain.breaches.join("\n"));
}
