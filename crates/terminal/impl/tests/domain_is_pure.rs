//! The domain is pure, as `keepdeck-purity` reads a domain's source: it names
//! only the VT screen it builds a Frame from, and keepdeck-vt holds itself
//! pure by its own test (its `tests/pure.rs`); serde, which reads the page's
//! layout and writes the marker's format as the domain's data, and ts-rs,
//! which types that data for the page; keepdeck-fsm, which its machines are
//! written against; the lifecycle's api, pure too, whose session id a
//! view's terminal is named by; the terminal's own api, pure too, which
//! holds its grid and its cell; and regex, which compiles and matches a
//! search's needle.

use std::path::Path;

#[test]
fn the_domain_names_nothing_that_does_io_and_nothing_of_the_infrastructure() {
    let domain = keepdeck_purity::read(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &[
            "keepdeck_fsm",
            "keepdeck_lifecycle_api",
            "keepdeck_terminal_api",
            "keepdeck_vt",
            "regex",
            "serde",
            "ts_rs",
        ],
    );
    assert!(
        domain.dependencies.contains("keepdeck_vt"),
        "the manifest's dependencies were read: {:?}",
        domain.dependencies
    );
    assert!(
        domain.dependencies.contains("wgpu"),
        "the infrastructure's dependencies were read too: {:?}",
        domain.dependencies
    );
    // mod, frame/mod, frame/build, layout, theme, metrics, marker, place,
    // epochs, keys, terminal, display
    assert!(
        domain.files.len() >= 12,
        "the domain's files were found: {:?}",
        domain.files
    );
    assert!(
        domain.breaches.is_empty(),
        "the domain is not pure:\n{}",
        domain.breaches.join("\n")
    );
}
