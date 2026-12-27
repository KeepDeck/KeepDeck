//! The domain is pure, as `keepdeck-purity` reads a domain's source: it
//! names only the derives that describe its types on the wire, the text
//! rules' pure tools (regex and its Unicode case tables, normalization)
//! and the machine framework — none of the store's.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(Path::new(env!("CARGO_MANIFEST_DIR")), &["keepdeck_fsm", "serde", "serde_json", "ts_rs", "regex", "regex_syntax", "unicode_normalization"]);
    assert!(domain.dependencies.contains("diesel"), "the manifest's dependencies were read: {:?}", domain.dependencies);
    assert!(domain.files.len() >= 4, "the domain's files were found: {:?}", domain.files);
    assert!(domain.breaches.is_empty(), "the domain is not pure:\n{}", domain.breaches.join("\n"));
}
