//! keepdeck-vt does no IO, keeps no time, draws no randomness and starts no
//! thread, as its README says: `keepdeck-purity` reads its whole source for
//! that. Its four dependencies are unicode-width, for how many columns a
//! character takes, unicode-segmentation, for where one grapheme cluster
//! ends, lz4_flex, which packs and unpacks the history's closed blocks
//! (its block format only: no frame, no std), and crc32fast for the record
//! checksums.

use std::path::Path;

#[test]
fn keepdeck_vt_names_nothing_that_does_io_keeps_time_or_starts_a_thread() {
    let vt = keepdeck_purity::read_utility(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &[
            "crc32fast",
            "lz4_flex",
            "unicode_segmentation",
            "unicode_width",
        ],
    );
    assert_eq!(
        vt.dependencies.iter().collect::<Vec<_>>(),
        [
            "crc32fast",
            "lz4_flex",
            "unicode_segmentation",
            "unicode_width"
        ],
        "crc32fast, lz4_flex, unicode-width and unicode-segmentation are its dependencies"
    );
    // lib, attrs, buffers, buffers/check, cell, changes, charset, color,
    // diff_run/{mod, classify}, emulator, emulator/{apply, check, osc},
    // encode/{mod, keys, mouse, move_to_cell, paste}, facts, facts/base64,
    // lines/{mod, block, line, pack, reconcile, reference, store}, modes,
    // parser/{mod, params, table, utf8}, pen, props/{mod, run, streams},
    // screen/{mod, check, history, print, reflow, resize, ring}, view,
    // width/{mod, sets}: the fuzzing's, the properties' and the
    // diff-run's own code is held to the same rules, all but their
    // `tests.rs`
    assert!(vt.files.len() >= 40, "its source was found: {:?}", vt.files);
    assert!(
        vt.breaches.is_empty(),
        "keepdeck-vt is not pure:\n{}",
        vt.breaches.join("\n")
    );
}
