//! The domain is pure, as `keepdeck-purity` reads a domain's source: it names
//! only the derives that describe the permission on the wire.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(Path::new(env!("CARGO_MANIFEST_DIR")), &["serde", "ts_rs"]);
    assert!(
        domain.dependencies.contains("objc2_user_notifications"),
        "the manifest's dependencies were read: {:?}",
        domain.dependencies
    );
    assert!(!domain.files.is_empty(), "the domain's files were found");
    assert!(domain.breaches.is_empty(), "the domain is not pure:\n{}", domain.breaches.join("\n"));
}
