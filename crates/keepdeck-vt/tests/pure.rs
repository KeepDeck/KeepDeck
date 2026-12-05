//! keepdeck-vt does no IO, keeps no time, draws no randomness and starts no
//! thread, as its README says: `keepdeck-purity` reads its whole source for
//! that, and unicode-width is its one dependency.

use std::path::Path;

#[test]
fn keepdeck_vt_names_nothing_that_does_io_keeps_time_or_starts_a_thread() {
    let vt =
        keepdeck_purity::read_utility(Path::new(env!("CARGO_MANIFEST_DIR")), &["unicode_width"]);
    assert_eq!(
        vt.dependencies.iter().collect::<Vec<_>>(),
        ["unicode_width"],
        "unicode-width is its one dependency"
    );
    // lib, attrs, color, emulator, grid, lines/mod, parser
    assert!(vt.files.len() >= 7, "its source was found: {:?}", vt.files);
    assert!(
        vt.breaches.is_empty(),
        "keepdeck-vt is not pure:\n{}",
        vt.breaches.join("\n")
    );
}
