//! Key presses on ABC and Russian – PC, against xterm 5.5's key path in a
//! macOS WebKit pane.

use keepdeck_vt::encode_key;

use crate::keys_rows::rows;

#[test]
fn keys_match_xterm() {
    let rows = rows(include_str!("conformance/keys.json"));
    assert!(rows.len() > 2_500, "the table was read");
    for (place, press, cursor_keys_app, xterm, _) in rows {
        assert_eq!(
            encode_key(&press, cursor_keys_app),
            xterm,
            "{place}: {press:?}"
        );
    }
}
