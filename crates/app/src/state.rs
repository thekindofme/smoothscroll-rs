use crate::config::Config;
use crate::poster::Template;
use engine::{Engine, Modifiers, Settings};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

pub struct Input {
    pub enabled: bool,
    pub settings: Settings,
    pub bindings: [Option<u16>; 3],
    pub modifiers: Modifiers,
}

impl Input {
    fn from_config(config: &Config) -> Self {
        Self {
            enabled: config.enabled,
            settings: config.settings(),
            bindings: config.bindings(),
            modifiers: Modifiers::default(),
        }
    }
}

#[derive(Default)]
pub struct Animation {
    pub engine: Engine,
    pub template: Option<Template>,
}

impl Animation {
    pub fn stop(&mut self) {
        self.engine.stop();
        self.template = None;
        crate::clock::stop();
    }
}

pub struct Shared {
    pub input: Mutex<Input>,
    pub animation: Mutex<Animation>,
}

pub fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared {
        input: Mutex::new(Input::from_config(&Config::default())),
        animation: Mutex::new(Animation::default()),
    })
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn apply_config(config: &Config) {
    let shared = shared();
    let mut animation = lock(&shared.animation);
    let mut input = lock(&shared.input);
    if input.bindings != config.bindings() || !config.enabled {
        input.modifiers = Modifiers::default();
    }
    if input.enabled && !config.enabled {
        animation.stop();
    }
    input.enabled = config.enabled;
    input.bindings = config.bindings();
    input.settings = config.settings();
}
