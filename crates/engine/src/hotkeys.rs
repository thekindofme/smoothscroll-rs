use crate::Modifiers;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModifierFamily {
    Shift,
    Control,
    Option,
    Command,
    Function,
}

pub fn modifier_family(keycode: u16) -> Option<ModifierFamily> {
    match keycode {
        56 | 60 => Some(ModifierFamily::Shift),
        59 | 62 => Some(ModifierFamily::Control),
        58 | 61 => Some(ModifierFamily::Option),
        54 | 55 => Some(ModifierFamily::Command),
        63 | 179 => Some(ModifierFamily::Function),
        _ => None,
    }
}

pub fn key_label(keycode: u16) -> &'static str {
    match modifier_family(keycode) {
        Some(ModifierFamily::Shift) => return "⇧ Shift",
        Some(ModifierFamily::Control) => return "⌃ Control",
        Some(ModifierFamily::Option) => return "⌥ Option",
        Some(ModifierFamily::Command) => return "⌘ Command",
        Some(ModifierFamily::Function) => return "Fn",
        None => {}
    }

    match keycode {
        0 => "A",
        1 => "S",
        2 => "D",
        3 => "F",
        4 => "H",
        5 => "G",
        6 => "Z",
        7 => "X",
        8 => "C",
        9 => "V",
        10 => "§",
        11 => "B",
        12 => "Q",
        13 => "W",
        14 => "E",
        15 => "R",
        16 => "Y",
        17 => "T",
        18 => "1",
        19 => "2",
        20 => "3",
        21 => "4",
        22 => "6",
        23 => "5",
        24 => "=",
        25 => "9",
        26 => "7",
        27 => "-",
        28 => "8",
        29 => "0",
        30 => "]",
        31 => "O",
        32 => "U",
        33 => "[",
        34 => "I",
        35 => "P",
        36 => "↩ Return",
        37 => "L",
        38 => "J",
        39 => "'",
        40 => "K",
        41 => ";",
        42 => "\\",
        43 => ",",
        44 => "/",
        45 => "N",
        46 => "M",
        47 => ".",
        48 => "⇥ Tab",
        49 => "Space",
        50 => "`",
        51 => "⌫ Delete",
        64 => "F17",
        65 => "Keypad .",
        67 => "Keypad *",
        69 => "Keypad +",
        71 => "Keypad Clear",
        72 => "Volume Up",
        73 => "Volume Down",
        74 => "Mute",
        75 => "Keypad /",
        76 => "Keypad Enter",
        78 => "Keypad -",
        79 => "F18",
        80 => "F19",
        81 => "Keypad =",
        82 => "Keypad 0",
        83 => "Keypad 1",
        84 => "Keypad 2",
        85 => "Keypad 3",
        86 => "Keypad 4",
        87 => "Keypad 5",
        88 => "Keypad 6",
        89 => "Keypad 7",
        90 => "F20",
        91 => "Keypad 8",
        92 => "Keypad 9",
        93 => "¥",
        94 => "_",
        95 => "Keypad ,",
        96 => "F5",
        97 => "F6",
        98 => "F7",
        99 => "F3",
        100 => "F8",
        101 => "F9",
        102 => "Eisu",
        103 => "F11",
        104 => "Kana",
        105 => "F13",
        106 => "F16",
        107 => "F14",
        109 => "F10",
        111 => "F12",
        113 => "F15",
        114 => "Help",
        115 => "Home",
        116 => "Page Up",
        117 => "⌦ Forward Delete",
        118 => "F4",
        119 => "End",
        120 => "F2",
        121 => "Page Down",
        122 => "F1",
        123 => "←",
        124 => "→",
        125 => "↓",
        126 => "↑",
        131 => "App Exposé",
        160 => "Mission Control",
        176 => "Dictation",
        177 => "Spotlight",
        178 => "Do Not Disturb",
        _ => "Unknown key",
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlagState {
    pub shift: bool,
    pub control: bool,
    pub option: bool,
    pub command: bool,
    pub function: bool,
}

impl Modifiers {
    pub fn update_key(&mut self, bindings: [Option<u16>; 3], keycode: u16, down: bool) {
        if modifier_family(keycode).is_some() {
            return;
        }
        for (binding, held) in
            bindings
                .into_iter()
                .zip([&mut self.dash, &mut self.toggle, &mut self.block])
        {
            if binding == Some(keycode) {
                *held = down;
            }
        }
    }

    pub fn update_flags(&mut self, bindings: [Option<u16>; 3], flags: FlagState) {
        for (binding, held) in
            bindings
                .into_iter()
                .zip([&mut self.dash, &mut self.toggle, &mut self.block])
        {
            *held = match binding.and_then(modifier_family) {
                Some(ModifierFamily::Shift) => flags.shift,
                Some(ModifierFamily::Control) => flags.control,
                Some(ModifierFamily::Option) => flags.option,
                Some(ModifierFamily::Command) => flags.command,
                Some(ModifierFamily::Function) => flags.function,
                None => continue,
            };
        }
    }
}
