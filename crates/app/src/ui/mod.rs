use std::cell::Cell;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSControlStateValue, NSControlStateValueOff, NSControlStateValueOn};

use crate::{config::Config, schedule_timer, state, tap};

pub mod settings;
pub mod status;

thread_local! {
    static CONFIG: Cell<Config> = Cell::new(Config::default());
    static SAVE_PENDING: Cell<bool> = const { Cell::new(false) };
}

pub fn load_config(mtm: MainThreadMarker) {
    let config = Config::load();
    CONFIG.set(config);
    state::apply_config(&config);
    enable_if_hidden(mtm);
}

pub fn enable_if_hidden(mtm: MainThreadMarker) {
    if config().hide_status_icon {
        update_config(mtm, |config| config.enabled = true);
    }
}

pub fn config() -> Config {
    CONFIG.get()
}

pub fn update_config(mtm: MainThreadMarker, change: impl FnOnce(&mut Config)) {
    let previous = config();
    let mut config = previous;
    change(&mut config);
    if config.hide_status_icon && !previous.hide_status_icon {
        config.enabled = true;
    }
    if config == previous {
        return;
    }

    let rebind = config.bindings() != previous.bindings();
    if rebind {
        tap::stop(mtm);
    }
    CONFIG.set(config);
    state::apply_config(&config);
    if rebind {
        crate::refresh_taps(mtm, false);
    }
    if !SAVE_PENDING.replace(true) {
        schedule_timer(
            0.3,
            false,
            |_, _| {
                CONFIG.get().save();
                SAVE_PENDING.set(false);
            },
            mtm,
        );
    }
}

fn checkmark(checked: bool) -> NSControlStateValue {
    if checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    }
}
