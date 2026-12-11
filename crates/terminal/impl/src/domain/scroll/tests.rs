use super::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `a` is `b` to within `by`.
fn near(a: f64, b: f64, by: f64) -> bool {
    (a - b).abs() <= by
}

fn sample(velocity: f64) -> Option<Sample> {
    Some(Sample {
        velocity,
        at: ms(100),
    })
}

#[test]
fn a_first_sample_is_measured_over_the_decay_interval() {
    let first = record(None, 8.0, ms(100));
    assert!(near(first.velocity, 1000.0, 1e-9), "{first:?}");
    assert_eq!(first.at, ms(100));
}

#[test]
fn a_sample_is_measured_since_the_last_and_never_over_less_than_4_ms() {
    let prev = sample(0.0);
    assert!(near(record(prev, 10.0, ms(110)).velocity, 1000.0, 1e-9));
    assert!(
        near(record(prev, 10.0, ms(101)).velocity, 2500.0, 1e-9),
        "a step under 4 ms counts as 4 ms"
    );
    assert!(
        near(record(prev, 10.0, ms(100)).velocity, 2500.0, 1e-9),
        "events delivered together"
    );
    assert!(near(record(prev, -10.0, ms(110)).velocity, -1000.0, 1e-9));
}

#[test]
fn the_clamp_keeps_the_sign() {
    assert_eq!(clamped_for_momentum(1e6), MOMENTUM_MAX_VELOCITY);
    assert_eq!(clamped_for_momentum(-1e6), -MOMENTUM_MAX_VELOCITY);
    assert_eq!(clamped_for_momentum(-300.0), -300.0);
}

#[test]
fn the_speed_decays_by_its_factor_every_8_ms() {
    assert!(near(decay(1000.0, ms(8)), 968.0, 1e-9));
    assert!(near(decay(1000.0, ms(16)), 937.024, 1e-9));
    assert!(near(decay(-1000.0, ms(8)), -968.0, 1e-9));
    assert_eq!(decay(1000.0, Duration::ZERO), 1000.0);
}

#[test]
fn a_gesture_glides_on_only_from_the_threshold_and_at_most_at_the_cap() {
    assert_eq!(momentum(None, ms(100)), None, "no movement");
    assert_eq!(momentum(sample(49.9), ms(100)), None);
    assert_eq!(momentum(sample(-49.9), ms(100)), None);
    assert_eq!(
        momentum(sample(MOMENTUM_THRESHOLD), ms(100)),
        Some(MOMENTUM_THRESHOLD)
    );
    assert_eq!(momentum(sample(-120.0), ms(100)), Some(-120.0));
    assert_eq!(momentum(sample(1e6), ms(100)), Some(MOMENTUM_MAX_VELOCITY));
    assert_eq!(
        momentum(sample(-1e6), ms(100)),
        Some(-MOMENTUM_MAX_VELOCITY)
    );
}

#[test]
fn a_speed_measured_longer_ago_than_a_gesture_s_end_is_no_speed() {
    assert_eq!(momentum(sample(500.0), ms(150)), Some(500.0), "50 ms ago");
    assert_eq!(
        momentum(sample(500.0), ms(151)),
        None,
        "still for longer: the gesture was over"
    );
}

#[test]
fn a_glide_from_the_cap_stops_after_about_1_87_s() {
    let stop = stops_after(MOMENTUM_MAX_VELOCITY).as_secs_f64();
    assert!(near(stop, 1.8697, 1e-3), "{stop}");
    assert_eq!(stops_after(-MOMENTUM_MAX_VELOCITY).as_secs_f64(), stop);
    assert_eq!(stops_after(MOMENTUM_MIN_VELOCITY), Duration::ZERO);
    assert_eq!(stops_after(0.5), Duration::ZERO);
    assert!(
        near(
            decay(MOMENTUM_MAX_VELOCITY, stops_after(MOMENTUM_MAX_VELOCITY)),
            1.0,
            1e-6
        ),
        "it stops where the speed reaches the minimum"
    );
}

#[test]
fn a_glide_starts_where_it_starts_goes_on_and_stands_still_once_stopped() {
    let glide = Segment {
        o0: 30.0,
        v0: MOMENTUM_MAX_VELOCITY,
        t0: ms(1000),
    };
    assert_eq!(offset_at(&glide, ms(1000)), 30.0);
    assert_eq!(offset_at(&glide, ms(400)), 30.0, "nothing before it starts");
    let mut last = 30.0;
    for at in (1008..3000).step_by(8) {
        let now = offset_at(&glide, ms(at));
        assert!(now >= last, "{at} ms: {now} < {last}");
        last = now;
    }
    let stop = glide.t0 + stops_after(glide.v0);
    let end = offset_at(&glide, stop);
    assert!(near(end - 30.0, 491.7, 0.1), "travel {}", end - 30.0);
    assert_eq!(
        offset_at(&glide, stop + ms(500)),
        end,
        "still after its stop"
    );
}

#[test]
fn a_glide_goes_the_way_of_its_speed() {
    let glide = Segment {
        o0: 0.0,
        v0: -500.0,
        t0: Duration::ZERO,
    };
    let end = offset_at(&glide, Duration::from_secs(10));
    assert!(near(end, -122.7, 0.1), "{end}");
}

#[test]
fn the_closed_form_follows_claude_wrappers_8_ms_tick() {
    // The integrator it replaces: every 8 ms the speed decays, the offset
    // moves by the decayed speed, and the glide stops below the minimum.
    let (mut velocity, mut offset) = (MOMENTUM_MAX_VELOCITY, 0.0);
    loop {
        velocity = decay(velocity, MOMENTUM_DECAY_INTERVAL);
        if velocity.abs() < MOMENTUM_MIN_VELOCITY {
            break;
        }
        offset += velocity * MOMENTUM_DECAY_INTERVAL.as_secs_f64();
    }
    let glide = Segment {
        o0: 0.0,
        v0: MOMENTUM_MAX_VELOCITY,
        t0: Duration::ZERO,
    };
    let closed = offset_at(&glide, Duration::from_secs(10));
    assert!(
        near(closed, offset, offset * 0.03),
        "closed {closed}, ticked {offset}"
    );
}

#[test]
fn option_scrolls_five_times_as_far_and_shift_is_the_screen_s() {
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    let option = Mods {
        alt: true,
        ..Mods::default()
    };
    let both = Mods {
        shift: true,
        alt: true,
        ..Mods::default()
    };
    let others = Mods {
        ctrl: true,
        meta: true,
        ..Mods::default()
    };
    assert_eq!(amount(12.0, Mods::default()), 12.0);
    assert_eq!(amount(12.0, shift), 12.0, "the screen reads none of it");
    assert_eq!(amount(12.0, both), 60.0);
    assert_eq!(amount(-12.0, option), -60.0);
    assert_eq!(amount(12.0, others), 12.0);
}

#[test]
fn a_turn_takes_whole_lines_and_carries_the_rest_either_way() {
    assert_eq!(lines(0.0, 25.0, 10.0), (2, 0.5));
    assert_eq!(lines(0.5, 5.0, 10.0), (1, 0.0), "the half carried");
    assert_eq!(lines(0.0, -25.0, 10.0), (2, -0.5));
    assert_eq!(lines(-0.5, -5.0, 10.0), (1, 0.0));
    assert_eq!(lines(0.5, -10.0, 10.0), (0, -0.5), "turned back");
    assert_eq!(lines(0.25, 0.0, 10.0), (0, 0.25), "no movement keeps it");
    assert_eq!(lines(0.25, 25.0, 0.0), (0, 0.25), "a row of no height");
}
