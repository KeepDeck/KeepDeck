//! The domain is pure, as `keepdeck-purity` reads a domain's source: it
//! names only the machine framework, the lifecycle's ids, the terminal's
//! cell, and the derives that describe its types on the wire.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &[
            "keepdeck_fsm",
            "keepdeck_lifecycle_api",
            "keepdeck_terminal_api",
            "serde",
            "ts_rs",
        ],
    );
    assert!(
        domain.dependencies.contains("keepdeck_lifecycle_api"),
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
