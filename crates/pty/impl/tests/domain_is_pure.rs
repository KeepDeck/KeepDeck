//! The domain is pure, as `keepdeck-purity` reads a domain's source: it names
//! only the framework it writes its machine against, the lifecycle's api for
//! the ids a session is known by, and serde and ts-rs, which carry the spawn
//! request and a session's events as the domain's data, and type them for
//! the page.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["keepdeck_fsm", "keepdeck_lifecycle_api", "serde", "ts_rs"],
    );
    assert!(
        domain.dependencies.contains("keepdeck_pty"),
        "the infrastructure's dependencies were read too: {:?}",
        domain.dependencies
    );
    assert!(
        !domain.files.is_empty(),
        "the domain's files were found: {:?}",
        domain.files
    );
    assert!(
        domain.breaches.is_empty(),
        "the domain is not pure:\n{}",
        domain.breaches.join("\n")
    );
}
