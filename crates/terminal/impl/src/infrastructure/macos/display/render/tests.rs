use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// A sink that keeps what it is told.
fn kept() -> (Facts, Arc<Mutex<Vec<Fact>>>) {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&kept);
    let facts: Facts = Arc::new(move |fact| into.lock().unwrap().push(fact));
    (facts, kept)
}

#[test]
fn a_render_thread_that_panics_says_it_stopped() {
    let (facts, kept) = kept();
    reporting_a_panic(&facts, || panic!("a paint bug"));
    assert!(
        matches!(kept.lock().unwrap().as_slice(), [Fact::RenderStopped]),
        "{:?}",
        kept.lock().unwrap()
    );
}

#[test]
fn a_lost_device_is_told_as_the_port_s_own_code() {
    use crate::infrastructure::paint::LostReason;
    assert!(matches!(
        reported(GpuFact::Fault(GpuFault::Lost(LostReason::Unknown))),
        Fact::Display(DisplayFact::DeviceLost)
    ));
    assert!(matches!(
        reported(GpuFact::Rebuilt),
        Fact::Gpu(GpuFact::Rebuilt)
    ));
}

#[test]
fn a_render_thread_that_ends_says_nothing() {
    let (facts, kept) = kept();
    reporting_a_panic(&facts, || {});
    assert!(kept.lock().unwrap().is_empty());
}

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
