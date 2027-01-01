//! The domain is pure, as `keepdeck-purity` reads a domain's source: beside
//! the machine framework it names only what reads and writes JSON values,
//! what writes their types down for the page, the calendar and persistent collections.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(Path::new(env!("CARGO_MANIFEST_DIR")), &["keepdeck_calendar", "keepdeck_fsm", "rpds", "serde", "serde_json", "ts_rs"]);
    assert!(domain.dependencies.contains("rusqlite"), "the manifest's dependencies were read: {:?}", domain.dependencies);
    assert!(domain.files.len() >= 7, "the domain's files were found: {:?}", domain.files);
    assert!(domain.breaches.is_empty(), "the domain is not pure:\n{}", domain.breaches.join("\n"));
}

/// The calendar reads this computer's settings to make a zone, so the domain
/// is handed one.
#[test]
fn the_domain_is_handed_its_zone_and_makes_none() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let makers = ["Zone::reader", "Zone::named", "keepdeck_calendar::Zone::reader", "keepdeck_calendar::Zone::named"];
    let domain = keepdeck_purity::read(root, &[]);
    assert!(domain.files.iter().any(|file| file.ends_with("figures/spans.rs")), "the files that name it were found: {:?}", domain.files);
    for file in &domain.files {
        let read = keepdeck_purity::read_file(root, file.to_str().expect("a path in UTF-8"), &makers);
        assert!(read.breaches.is_empty(), "the domain makes a zone:\n{}", read.breaches.join("\n"));
    }
}
