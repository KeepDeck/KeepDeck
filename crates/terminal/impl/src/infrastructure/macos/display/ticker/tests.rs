use std::time::{Duration, Instant};

use super::*;

#[test]
fn the_view_link_from_14_and_core_video_before() {
    assert_eq!(kind(true), Kind::View);
    assert_eq!(kind(false), Kind::Cv);
}

#[test]
#[allow(deprecated)]
fn core_video_ticks_at_the_display_s_rate_and_pauses() {
    let (input, inputs) = mpsc::channel();
    let beat = Arc::new(Beat::new(input));
    let ticker = Ticker::cv(CGMainDisplayID(), Arc::clone(&beat)).expect("a CVDisplayLink");
    let ticks = ticker.ticks();
    let Ticks::Cv { link, .. } = &*ticks else {
        panic!("a CVDisplayLink ticker");
    };
    let period = link.0.nominal_output_video_refresh_period();
    let rate = f64::from(period.timeScale) / period.timeValue as f64;

    ticks.want(true);
    let start = Instant::now();
    let mut count = 0u32;
    while start.elapsed() < Duration::from_secs(1) {
        if let Ok(Input::Tick) = inputs.recv_timeout(Duration::from_millis(100)) {
            beat.taken();
            count += 1;
        }
    }
    let measured = f64::from(count) / start.elapsed().as_secs_f64();
    assert!(
        (measured - rate).abs() <= rate * 0.1,
        "{measured:.1} ticks a second at a nominal {rate:.1} Hz"
    );

    ticks.want(false);
    beat.taken();
    while inputs.recv_timeout(Duration::from_millis(50)).is_ok() {
        beat.taken();
    }
    assert!(
        inputs.recv_timeout(Duration::from_millis(200)).is_err(),
        "no tick once stopped"
    );
}

#[test]
fn a_tick_not_taken_is_not_queued_again() {
    let (input, inputs) = mpsc::channel();
    let beat = Beat::new(input);
    beat.tick();
    beat.tick();
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick)));
    assert!(inputs.try_recv().is_err(), "one tick queued at most");
    beat.taken();
    beat.tick();
    assert!(matches!(inputs.try_recv(), Ok(Input::Tick)));
}
