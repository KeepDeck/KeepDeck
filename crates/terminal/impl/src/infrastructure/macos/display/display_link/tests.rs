use std::time::{Duration, Instant};

use super::*;

#[test]
#[allow(deprecated)]
fn core_video_ticks_at_the_display_s_rate_and_pauses() {
    let (input, inputs) = mpsc::channel();
    let queue = Arc::new(TickQueue::new(input));
    let link = DisplayLink::cv(CGMainDisplayID(), Arc::clone(&queue)).expect("a CVDisplayLink");
    let ticks = link.switch();
    let LinkSwitch::Cv { link, .. } = &*ticks else {
        panic!("a CVDisplayLink");
    };
    let period = link.0.nominal_output_video_refresh_period();
    let rate = f64::from(period.timeScale) / period.timeValue as f64;

    ticks.want(true);
    let start = Instant::now();
    let mut count = 0u32;
    while start.elapsed() < Duration::from_secs(1) {
        if let Ok(Input::Tick) = inputs.recv_timeout(Duration::from_millis(100)) {
            queue.taken();
            count += 1;
        }
    }
    // Loose enough for a loaded machine, tight enough to catch every other
    // refresh, or two ticks a refresh; the harness measures the rate itself.
    let measured = f64::from(count) / start.elapsed().as_secs_f64();
    assert!(
        (measured - rate).abs() <= rate * 0.25,
        "{measured:.1} ticks a second at a nominal {rate:.1} Hz"
    );

    ticks.want(false);
    queue.taken();
    while inputs.recv_timeout(Duration::from_millis(50)).is_ok() {
        queue.taken();
    }
    assert!(
        inputs.recv_timeout(Duration::from_millis(200)).is_err(),
        "no tick once stopped"
    );
}

#[test]
fn a_tick_not_taken_is_not_queued_again() {
    let (input, inputs) = mpsc::channel();
    let queue = TickQueue::new(input);
    queue.tick();
    queue.tick();
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick)));
    assert!(inputs.try_recv().is_err(), "one tick queued at most");
    queue.taken();
    queue.tick();
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick)));
}
