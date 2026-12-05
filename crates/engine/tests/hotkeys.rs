use engine::{hotkeys::FlagState, Modifiers};

#[test]
fn modifier_bindings_follow_wheel_flags() {
    let none = FlagState::default();
    let mut held = Modifiers::default();
    for (sides, flags) in [
        (
            [56, 60],
            FlagState {
                shift: true,
                ..none
            },
        ),
        (
            [59, 62],
            FlagState {
                control: true,
                ..none
            },
        ),
        (
            [58, 61],
            FlagState {
                option: true,
                ..none
            },
        ),
        (
            [55, 54],
            FlagState {
                command: true,
                ..none
            },
        ),
        (
            [63, 179],
            FlagState {
                function: true,
                ..none
            },
        ),
    ] {
        for side in sides {
            let bindings = [Some(side), None, None];
            held.update_flags(bindings, flags);
            assert!(held.dash);
            held.update_flags(bindings, none);
            assert!(!held.dash);
        }
    }
}

#[test]
fn bound_keys_release_independently() {
    let mut held = Modifiers::default();
    let bindings = [Some(0), Some(96), Some(0)];
    for key in [0, 0, 96, 1] {
        held.update_key(bindings, key, true);
    }
    held.update_flags(bindings, FlagState::default());
    assert!(held.dash && held.toggle && held.block);
    held.update_key(bindings, 0, false);
    assert!(!held.dash && held.toggle && !held.block);
    held.update_key(bindings, 96, false);
    assert_eq!(held, Modifiers::default());
}
