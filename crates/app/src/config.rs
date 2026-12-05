use engine::Settings;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Config {
    pub hide_status_icon: bool,
    pub enabled: bool,
    pub smooth: bool,
    pub reverse: bool,
    pub dash_key: Option<u16>,
    pub toggle_key: Option<u16>,
    pub block_key: Option<u16>,
    pub step: f64,
    pub speed: f64,
    pub duration: f64,
}

impl Default for Config {
    fn default() -> Self {
        let s = Settings::DEFAULT;
        Self {
            hide_status_icon: false,
            enabled: true,
            smooth: s.smooth,
            reverse: s.reverse,
            dash_key: Some(58),   // Option
            toggle_key: Some(56), // Shift
            block_key: Some(55),  // Command
            step: s.step,
            speed: s.speed,
            duration: s.duration,
        }
    }
}

impl Config {
    pub fn settings(&self) -> Settings {
        Settings {
            smooth: self.smooth,
            reverse: self.reverse,
            step: self.step,
            speed: self.speed,
            duration: self.duration,
        }
        .sanitized()
    }

    pub fn reset_scrolling(&mut self) {
        *self = Self {
            hide_status_icon: self.hide_status_icon,
            enabled: self.enabled,
            ..Self::default()
        };
    }

    pub fn bindings(&self) -> [Option<u16>; 3] {
        [self.dash_key, self.toggle_key, self.block_key]
    }

    pub fn load() -> Self {
        config_dir()
            .and_then(|dir| Self::read(&dir.join("config.json")))
            .unwrap_or_default()
    }

    fn read(path: &Path) -> io::Result<Self> {
        const LIMIT: u64 = 64 * 1024;
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self::from_bytes(&fs::read(path)?)?)
    }

    fn from_bytes(bytes: &[u8]) -> serde_json::Result<Self> {
        let fields: BTreeMap<String, &RawValue> = serde_json::from_slice(bytes)?;
        fn field<T: DeserializeOwned>(
            fields: &BTreeMap<String, &RawValue>,
            key: &str,
            default: T,
        ) -> T {
            fields
                .get(key)
                .and_then(|v| serde_json::from_str(v.get()).ok())
                .unwrap_or(default)
        }
        let d = Self::default();
        Ok(Self {
            hide_status_icon: field(&fields, "hide_status_icon", d.hide_status_icon),
            enabled: field(&fields, "enabled", d.enabled),
            smooth: field(&fields, "smooth", d.smooth),
            reverse: field(&fields, "reverse", d.reverse),
            dash_key: field(&fields, "dash_key", d.dash_key),
            toggle_key: field(&fields, "toggle_key", d.toggle_key),
            block_key: field(&fields, "block_key", d.block_key),
            step: field(&fields, "step", d.step),
            speed: field(&fields, "speed", d.speed),
            duration: field(&fields, "duration", d.duration),
        })
    }

    pub fn save(&self) {
        if let Err(error) = config_dir().and_then(|dir| self.save_to(&dir)) {
            eprintln!("smoothscroll: could not save settings: {error}");
        }
    }

    fn save_to(&self, directory: &Path) -> io::Result<()> {
        fs::create_dir_all(directory)?;
        let temp = directory.join("config.json.tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, directory.join("config.json"))
    }
}

fn config_dir() -> io::Result<PathBuf> {
    std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join("Library/Application Support/smoothscroll"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_binding_preserves_other_settings() {
        let config = Config::from_bytes(
            br#"{"dash_key":70000,"toggle_key":null,"step":1e400,"speed":4.5,"reverse":true}"#,
        )
        .unwrap();
        assert_eq!(
            config,
            Config {
                toggle_key: None,
                speed: 4.5,
                reverse: true,
                ..Config::default()
            }
        );
    }
}
