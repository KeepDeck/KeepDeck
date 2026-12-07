use std::time::Duration;

use super::*;

/// A precise event's values: `delta_y` points at 12.5 s of uptime, no phase,
/// no modifier.
fn scroll(delta_y: f64) -> Scroll {
    Scroll {
        delta_y,
        precise: true,
        phase: NSEventPhase(0),
        momentum_phase: NSEventPhase(0),
        timestamp: 12.5,
        flags: NSEventModifierFlags(0),
    }
}

#[test]
fn a_trackpad_moves_its_points_and_a_wheel_its_lines_as_points() {
    let precise = translate(scroll(-7.25));
    assert_eq!((precise.delta_px, precise.precise), (-7.25, true));
    let wheel = translate(Scroll {
        precise: false,
        ..scroll(2.0)
    });
    assert_eq!((wheel.delta_px, wheel.precise), (80.0, false), "40 a line");
}

#[test]
fn each_of_appkit_s_phase_bits_is_its_phase() {
    let bits = [
        (0, Phase::None),
        (1, Phase::Began),
        (2, Phase::Stationary),
        (4, Phase::Changed),
        (8, Phase::Ended),
        (16, Phase::Cancelled),
        (32, Phase::MayBegin),
        // Never given for a scroll.
        (64, Phase::None),
        (1 | 4, Phase::None),
    ];
    for (bit, named) in bits {
        let input = translate(Scroll {
            phase: NSEventPhase(bit),
            ..scroll(1.0)
        });
        assert_eq!(
            (input.phase, input.momentum_phase),
            (named, Phase::None),
            "{bit}"
        );
        let momentum = translate(Scroll {
            momentum_phase: NSEventPhase(bit),
            ..scroll(1.0)
        });
        assert_eq!(
            (momentum.phase, momentum.momentum_phase),
            (Phase::None, named),
            "{bit}"
        );
    }
}

#[test]
fn the_time_is_the_uptime_and_none_before_it_is_its_start() {
    assert_eq!(translate(scroll(1.0)).at, Duration::from_millis(12_500));
    let before = translate(Scroll {
        timestamp: -1.0,
        ..scroll(1.0)
    });
    assert_eq!(before.at, Duration::ZERO);
}

#[test]
fn the_modifiers_held_command_as_meta_option_as_alt() {
    let held = |bits| {
        translate(Scroll {
            flags: NSEventModifierFlags(bits),
            ..scroll(1.0)
        })
        .mods
    };
    assert_eq!(held(0), Mods::default());
    let only = |mods: Mods| mods;
    assert_eq!(
        held(1 << 17),
        only(Mods {
            shift: true,
            ..Mods::default()
        })
    );
    assert_eq!(
        held(1 << 18),
        only(Mods {
            ctrl: true,
            ..Mods::default()
        })
    );
    assert_eq!(
        held(1 << 19),
        only(Mods {
            alt: true,
            ..Mods::default()
        })
    );
    assert_eq!(
        held(1 << 20),
        only(Mods {
            meta: true,
            ..Mods::default()
        })
    );
    // Caps Lock and Fn are no modifier of the gesture's.
    assert_eq!(held(1 << 16 | 1 << 23), Mods::default());
}
