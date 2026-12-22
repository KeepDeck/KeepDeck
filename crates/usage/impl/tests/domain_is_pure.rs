//! The domain is pure, as `keepdeck-purity` reads a domain's source: beside
//! the machine framework it names only what reads and writes JSON values and
//! writes their types down for the page.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(Path::new(env!("CARGO_MANIFEST_DIR")), &["keepdeck_fsm", "serde", "serde_json", "ts_rs"]);
    assert!(domain.dependencies.contains("rusqlite"), "the manifest's dependencies were read: {:?}", domain.dependencies);
    assert!(domain.files.len() >= 7, "the domain's files were found: {:?}", domain.files);
    assert!(domain.breaches.is_empty(), "the domain is not pure:\n{}", domain.breaches.join("\n"));
}
