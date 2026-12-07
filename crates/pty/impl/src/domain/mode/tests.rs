//! What a session's mode decides.

use super::*;

#[test]
fn a_pane_sessions_program_waits_and_a_bytes_sessions_output_is_dropped() {
    assert_eq!(when_full(SessionMode::Pane), WhenFull::Wait);
    assert_eq!(when_full(SessionMode::Bytes), WhenFull::Drop);
}
