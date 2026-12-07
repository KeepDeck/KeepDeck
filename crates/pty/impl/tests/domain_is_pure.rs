//! The domain is pure, as `keepdeck-purity` reads a domain's source: it names
//! only the framework it writes its machine against.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(Path::new(env!("CARGO_MANIFEST_DIR")), &["keepdeck_fsm"]);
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
