//! The domain is pure, as `keepdeck-purity` reads a domain's source: it
//! names only the machine framework and the derives that describe its phase
//! on the wire — none of what the infrastructure runs on.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["keepdeck_fsm", "serde", "ts_rs"],
    );
    assert!(
        domain.dependencies.contains("keepdeck_fs"),
        "the manifest's dependencies were read: {:?}",
        domain.dependencies
    );
    assert!(
        domain.files.len() >= 4,
        "the domain's files were found: {:?}",
        domain.files
    );
    assert!(
        domain.breaches.is_empty(),
        "the domain is not pure:\n{}",
        domain.breaches.join("\n")
    );
}
