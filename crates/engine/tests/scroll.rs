use engine::{Engine, Frame, Modifiers, Settings, WheelAction, WheelInput};

const TICK: f64 = 1.0 / 60.0;
const NO_MODS: Modifiers = Modifiers {
    dash: false,
    toggle: false,
    block: false,
};
const MIN_SETTINGS: Settings = Settings {
    step: 0.01,
    speed: 1.0,
    duration: 1.0,
    ..Settings::DEFAULT
};

fn wheel(engine: &mut Engine, y: f64, x: f64, settings: &Settings) {
    let WheelAction::Smooth(distance) = settings.on_wheel(WheelInput { y, x }, NO_MODS) else {
        panic!("expected a smooth wheel event");
    };
    engine.scroll(distance, settings.duration);
}

fn assert_same_animation(mut left: Engine, mut right: Engine, interval: f64) {
    for _ in 0..600 {
        let frame = left.on_frame(interval, NO_MODS);
        assert_eq!(frame, right.on_frame(interval, NO_MODS));
        if frame.finished {
            assert!(!left.is_active());
            assert!(!right.is_active());
            return;
        }
    }
    panic!("animations did not finish");
}

#[test]
fn sanitizes_non_finite_settings() {
    let settings = Settings {
        smooth: false,
        reverse: true,
        step: f64::NAN,
        speed: f64::INFINITY,
        duration: f64::NEG_INFINITY,
    };
    assert_eq!(
        settings.sanitized(),
        Settings {
            step: 33.6,
            speed: 10.0,
            duration: 1.0,
            ..settings
        }
    );
}

#[test]
fn bypass_preserves_raw_input() {
    let reverse = Settings {
        reverse: true,
        ..MIN_SETTINGS
    };
    let notch = WheelInput { y: 1.0, x: 0.0 };
    for input in [
        WheelInput::default(),
        WheelInput {
            x: f64::NAN,
            ..notch
        },
    ] {
        assert_eq!(
            reverse.on_wheel(input, NO_MODS),
            WheelAction::PassThrough { reverse: false }
        );
    }
    let bypass = WheelAction::PassThrough { reverse: true };
    assert_eq!(
        reverse.on_wheel(
            notch,
            Modifiers {
                block: true,
                ..NO_MODS
            }
        ),
        bypass
    );
    assert_eq!(
        Settings {
            smooth: false,
            ..reverse
        }
        .on_wheel(notch, NO_MODS),
        bypass
    );
    for (y, x) in [(0.1, 0.0), (1.0, -0.25)] {
        assert_eq!(reverse.on_wheel(WheelInput { y, x }, NO_MODS), bypass);
    }
}

#[test]
fn same_direction_adds_distance() {
    let mut engine = Engine::default();
    wheel(&mut engine, 32.0, -12.0, &MIN_SETTINGS);
    wheel(&mut engine, 20.0, -8.0, &MIN_SETTINGS);
    let mut reference = Engine::default();
    wheel(&mut reference, 52.0, -20.0, &MIN_SETTINGS);
    assert_same_animation(engine, reference, TICK);
}

#[test]
fn reversal_preserves_filter_tail() {
    let mut engine = Engine::default();
    wheel(&mut engine, 100.0, 0.0, &MIN_SETTINGS);
    assert_eq!(engine.on_frame(TICK, NO_MODS), Frame::default());
    wheel(&mut engine, -60.0, 0.0, &MIN_SETTINGS);

    // The filter returns the previous 12.903-point sample, then mixes it with
    // -60 * 0.561. The carried 0.903 makes the second output 3 whole points.
    assert_eq!(engine.on_frame(TICK, NO_MODS).y, 12.0);
    assert_eq!(engine.on_frame(TICK, NO_MODS).y, 3.0);
    assert!(engine.on_frame(TICK, NO_MODS).y < 0.0);
}

#[test]
fn reverse_respects_minimum_step() {
    let mut engine = Engine::default();
    let reverse = Settings {
        reverse: true,
        ..Settings::DEFAULT
    };
    wheel(&mut engine, -0.5, 50.0, &reverse);

    let mut reference = Engine::default();
    wheel(&mut reference, 33.6, -50.0, &Settings::DEFAULT);
    assert_same_animation(engine, reference, TICK);
}

#[test]
fn dash_amplifies_normalized_input() {
    assert_eq!(
        Settings::DEFAULT.on_wheel(
            WheelInput { y: 1.0, x: -40.0 },
            Modifiers {
                dash: true,
                ..NO_MODS
            }
        ),
        WheelAction::Smooth(WheelInput {
            y: 33.6 * 13.5,
            x: -540.0
        })
    );
}

#[test]
fn toggle_redirects_vertical_frames() {
    let toggle = Modifiers {
        toggle: true,
        ..NO_MODS
    };
    for (input, toggled) in [
        ((100.0, 0.0), (0.0, 12.0)),
        ((0.0, -100.0), (0.0, -12.0)),
        ((100.0, -100.0), (12.0, -12.0)),
    ] {
        let mut engine = Engine::default();
        wheel(&mut engine, input.0, input.1, &MIN_SETTINGS);
        engine.on_frame(TICK, NO_MODS);
        let frame = engine.on_frame(TICK, toggle);
        assert!(frame.has_motion());
        assert_eq!((frame.y, frame.x), toggled);
        let next = engine.on_frame(TICK, NO_MODS);
        assert_eq!(next.y != 0.0, input.0 != 0.0);
        assert_eq!(next.x != 0.0, input.1 != 0.0);
    }
}

#[test]
fn refresh_rate_preserves_speed() {
    for (distance, duration) in [(1.0, 4.35), (1000.0, 5.0)] {
        let distance_at = |hz| {
            let mut engine = Engine::default();
            let settings = Settings {
                duration,
                ..Settings::DEFAULT
            };
            wheel(&mut engine, distance, 0.0, &settings);
            (0..hz)
                .map(|_| engine.on_frame(1.0 / f64::from(hz), NO_MODS).y)
                .sum::<f64>()
        };
        let at_60 = distance_at(60);
        let at_120 = distance_at(120);
        assert!(at_60 > 0.0);
        assert!(
            (at_60 - at_120).abs() / at_60 <= 0.01,
            "{at_60} vs {at_120}"
        );
    }
}

#[test]
fn frame_interval_limits() {
    for (interval, limit) in [(0.0, TICK / 8.0), (10.0, 0.1)] {
        let mut engine = Engine::default();
        let mut reference = Engine::default();
        for state in [&mut engine, &mut reference] {
            wheel(state, 100.0, 0.0, &MIN_SETTINGS);
            state.on_frame(TICK, NO_MODS);
        }
        assert_eq!(
            engine.on_frame(interval, NO_MODS),
            reference.on_frame(limit, NO_MODS)
        );
        assert_same_animation(engine, reference, TICK);
    }
}

#[test]
fn small_filtered_samples_add_up() {
    let mut engine = Engine::default();
    wheel(&mut engine, 6.0, -6.0, &MIN_SETTINGS);
    let mut posted = 0.0;
    for _ in 0..120 {
        let frame = engine.on_frame(TICK / 2.0, NO_MODS);
        assert_eq!(frame.x, -frame.y);
        let limit = if frame.finished { 2.0 } else { 1.0 };
        assert!((0.0..=limit).contains(&frame.y));
        posted += frame.y;
        if frame.finished {
            assert_eq!(posted, 6.0);
            return;
        }
    }
    panic!("small scroll did not finish");
}

#[test]
fn notch_and_burst_distance() {
    let low_step = Settings {
        step: 0.01,
        ..Settings::DEFAULT
    };
    for settings in [MIN_SETTINGS, Settings::DEFAULT, low_step] {
        for hz in [60, 120] {
            for input in [1.0_f64, 35.0] {
                for notches in [1, 5] {
                    let mut engine = Engine::default();
                    let interval = 1.0 / f64::from(hz);
                    let per_notch = input.max(settings.step) * settings.speed;
                    let expected = (per_notch * f64::from(notches)).round();
                    let case = format!("{settings:?}, {hz} Hz, {notches} × {input}");
                    let mut received = 0;
                    let mut posted = 0.0;
                    let mut finished = false;
                    for tick in 1..=600 {
                        while received < notches && received * 60 * hz <= tick * 1000 {
                            wheel(&mut engine, input, 0.0, &settings);
                            received += 1;
                        }
                        let frame = engine.on_frame(interval, NO_MODS);
                        assert_eq!(frame.x, 0.0, "{case}");
                        assert_eq!(frame.y.fract(), 0.0, "{case}");
                        assert!(
                            (0.0..=per_notch.ceil()).contains(&frame.y),
                            "{case}, frame {tick}: {frame:?}"
                        );
                        posted += frame.y;
                        if received == notches && frame.finished {
                            finished = true;
                            break;
                        }
                    }
                    assert!(finished && !engine.is_active(), "{case} did not finish");
                    assert_eq!(posted, expected, "{case}");
                }
            }
        }
    }
}

#[test]
fn half_points_with_toggle() {
    for toggle_from in [0, 7, usize::MAX] {
        let mut engine = Engine::default();
        wheel(&mut engine, -35.0, 0.0, &Settings::DEFAULT);
        let mut posted = (0.0, 0.0);
        for tick in 0..600 {
            let interval = if tick % 2 == 0 { TICK } else { TICK / 2.0 };
            let frame = engine.on_frame(
                interval,
                Modifiers {
                    toggle: tick >= toggle_from,
                    ..NO_MODS
                },
            );
            assert!(frame.y <= 0.0 && frame.x <= 0.0);
            posted.0 += frame.y;
            posted.1 += frame.x;
            if frame.finished {
                break;
            }
        }
        assert!(!engine.is_active());
        assert_eq!(posted.0 + posted.1, -95.0);
        assert_eq!(posted.0 < 0.0, toggle_from != 0);
        assert_eq!(posted.1 < 0.0, toggle_from != usize::MAX);
    }
}

#[test]
fn timeout_flushes_at_any_refresh_rate() {
    for hz in [60_u32, 120, 240] {
        let mut engine = Engine::default();
        let settings = Settings {
            duration: 5.0,
            ..MIN_SETTINGS
        };
        let target = 100_000_000.0;
        wheel(&mut engine, target, 0.0, &settings);
        let mut posted = 0.0;
        let mut ticks = 0;
        while engine.is_active() && ticks < hz * 11 {
            posted += engine.on_frame(1.0 / f64::from(hz), NO_MODS).y;
            ticks += 1;
        }
        assert!(ticks.abs_diff(10 * hz) <= 1);
        assert_eq!(posted, target);
        assert!(!engine.is_active());
    }
}

#[test]
fn variable_interval_conservation() {
    for hz in [60.0, 120.0, 144.0] {
        for settings in [
            Settings::DEFAULT,
            Settings {
                step: 100.0,
                speed: 10.0,
                duration: 1.5,
                ..MIN_SETTINGS
            },
            Settings {
                duration: 5.0,
                ..MIN_SETTINGS
            },
        ] {
            for sign in [-1.0, 1.0] {
                for stalled_tick in [None, Some(2), Some(10), Some(30)] {
                    let mut engine = Engine::default();
                    for _ in 0..5 {
                        wheel(&mut engine, sign * 34.0, -sign * 43.0, &settings);
                    }
                    let target =
                        |value: f64| (5.0 * value.max(settings.step) * settings.speed).round();
                    let (mut y, mut x) = (0.0, 0.0);
                    let mut seed = 42u32;
                    for tick in 0..1600 {
                        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                        let jitter = 0.9 + 0.2 * f64::from(seed) / f64::from(u32::MAX);
                        let interval = if Some(tick) == stalled_tick {
                            0.1
                        } else {
                            jitter / hz
                        };
                        let frame = engine.on_frame(interval, NO_MODS);
                        assert!(frame.y * sign >= 0.0 && frame.x * sign <= 0.0);
                        y += frame.y * sign;
                        x -= frame.x * sign;
                        assert!(y <= target(34.0) && x <= target(43.0));
                        if frame.finished {
                            assert!(frame.y.abs().max(frame.x.abs()) <= 2.0);
                            break;
                        }
                    }
                    assert!(!engine.is_active());
                    assert_eq!((y, x), (target(34.0), target(43.0)));
                }
            }
        }
    }
}

#[test]
fn toggle_with_horizontal_filter_residue() {
    let mut engine = Engine::default();
    wheel(&mut engine, 0.0, 3.0, &MIN_SETTINGS);
    engine.on_frame(TICK, NO_MODS);
    wheel(&mut engine, 100.0, 0.0, &MIN_SETTINGS);
    let toggle = Modifiers {
        toggle: true,
        ..NO_MODS
    };
    let mut horizontal = 0.0;
    while engine.is_active() {
        let frame = engine.on_frame(TICK, toggle);
        assert_eq!(frame.y, 0.0);
        horizontal += frame.x;
    }
    assert_eq!(horizontal, 102.0);
}

#[test]
fn stop_discards_momentum() {
    let mut engine = Engine::default();
    wheel(&mut engine, 100.0, 60.0, &MIN_SETTINGS);
    engine.on_frame(TICK / 2.0, NO_MODS);
    assert!(engine.on_frame(TICK / 2.0, NO_MODS).has_motion());
    engine.stop();
    assert!(!engine.is_active());
    assert_eq!(engine.on_frame(TICK, NO_MODS), Frame::default());

    let mut reference = Engine::default();
    for state in [&mut engine, &mut reference] {
        wheel(state, 42.0, 0.0, &Settings::DEFAULT);
    }
    assert_same_animation(engine, reference, TICK);
}
