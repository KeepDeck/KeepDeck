use std::time::{Duration, Instant};

use super::*;

#[test]
fn a_render_thread_never_handed_its_loop_ends() {
    let Started { hand, thread } = start().expect("a thread");
    drop(hand);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !thread.is_finished() {
        assert!(Instant::now() < deadline, "it waits on");
        thread::yield_now();
    }
}
