//! Scrollback eviction and the view's line numbers — the anchor for keeping a
//! scrolled-up viewport stable while output streams: the first row a view
//! holds is numbered by the lines evicted before it.

use keepdeck_vt::{LineNo, VtEmulator};

#[test]
fn scrollback_caps_and_counts_evictions() {
    // 2 visible rows, scrollback capped at 3 → buffer holds at most 5 rows.
    let mut em = VtEmulator::new(10, 2, 3);
    assert_eq!(em.view().first, LineNo(0));

    // Print well past capacity so the top erodes.
    for i in 0..20 {
        em.process(format!("L{i}\r\n").as_bytes());
    }

    // The buffer is capped at visible (2) + scrollback (3).
    let view = em.view();
    assert_eq!(view.rows.len(), 5);
    // Lines L0–L15 were evicted off the top, so the first row held is line 16.
    assert_eq!(view.first, LineNo(16));
    let first: String = view.rows[0].cells[..3].iter().map(|cell| cell.c).collect();
    assert_eq!(first, "L16");
}

#[test]
fn no_eviction_under_capacity() {
    // Stays within the buffer → nothing evicted.
    let mut em = VtEmulator::new(10, 2, 50);
    em.process(b"a\r\nb\r\nc\r\n");
    assert_eq!(em.view().first, LineNo(0));
}

#[test]
fn ed3_clear_scrollback_advances_evicted_anchor() {
    // ED 3 (CSI 3 J) drains scrollback. Those lines leave the top of the
    // buffer, so the first row's number must advance by the drained count —
    // else a scrolled-up viewport loses its anchor.
    let mut em = VtEmulator::new(10, 2, 50);
    for i in 0..6 {
        em.process(format!("L{i}\r\n").as_bytes());
    }
    // Six newlines from a 2-row viewport push ~5 rows into scrollback.
    let scrollback_before = em.view().rows.len() - 2;
    assert!(scrollback_before > 0, "expected non-empty scrollback");
    let first_before = em.view().first;

    em.process(b"\x1b[3J"); // ED 3 — clear scrollback

    assert_eq!(
        em.view().first,
        LineNo(first_before.0 + scrollback_before as u64),
        "ED 3 should advance the first row's number by the drained scrollback count"
    );
    // Scrollback is gone; only the visible region remains.
    assert_eq!(em.view().rows.len(), 2);
}
