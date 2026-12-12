use engine::Settings;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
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
            .and_then(|dir| Self::read(&dir))
            .unwrap_or_default()
    }

    fn read(directory: &Path) -> io::Result<Self> {
        const LIMIT: u64 = 64 * 1024;
        let file = fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(config_path(directory)?)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // The file can grow after the metadata check.
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self::from_bytes(&bytes)?)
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
        let number = |key, default: f64, (min, max)| field(&fields, key, default).clamp(min, max);
        let d = Self::default();
        Ok(Self {
            hide_status_icon: field(&fields, "hide_status_icon", d.hide_status_icon),
            enabled: field(&fields, "enabled", d.enabled),
            smooth: field(&fields, "smooth", d.smooth),
            reverse: field(&fields, "reverse", d.reverse),
            dash_key: field(&fields, "dash_key", d.dash_key),
            toggle_key: field(&fields, "toggle_key", d.toggle_key),
            block_key: field(&fields, "block_key", d.block_key),
            step: number("step", d.step, Settings::STEP_RANGE),
            speed: number("speed", d.speed, Settings::SPEED_RANGE),
            duration: number("duration", d.duration, Settings::DURATION_RANGE),
        })
    }

    pub fn save(&self) {
        if let Err(error) = config_dir().and_then(|dir| self.save_to(&dir)) {
            eprintln!("smoothscroll: could not save settings: {error}");
        }
    }

    fn save_to(&self, directory: &Path) -> io::Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
        let path = config_path(directory)?;
        let bytes = serde_json::to_vec_pretty(self)?;
        let temp = directory.join(format!("config.{}.tmp", std::process::id()));
        let mut file = fs::File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = file
            .write_all(&bytes)
            .and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

fn config_path(directory: &Path) -> io::Result<PathBuf> {
    if !directory.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(directory.join("config.json"))
}

fn config_dir() -> io::Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join("Library/Application Support/smoothscroll"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory unavailable"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_replaces_a_link_without_changing_its_target() -> io::Result<()> {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let dir = std::env::temp_dir().join(format!("smoothscroll-test-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let target = dir.join("original");
        fs::write(&target, "{}")?;
        let path = dir.join("config.json");
        symlink(&target, &path)?;
        assert!(Config::read(&dir).is_err());
        let config = Config {
            reverse: true,
            ..Config::default()
        };
        let temp = dir.join(format!("config.{}.tmp", std::process::id()));
        symlink(&target, &temp)?;
        assert!(config.save_to(&dir).is_err());
        fs::remove_file(temp)?;
        config.save_to(&dir)?;
        assert_eq!(fs::read_to_string(target)?, "{}");
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        assert_eq!(Config::read(&dir)?, config);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn loaded_values_match_the_settings_controls() {
        let config = Config::from_bytes(br#"{"step":-1,"speed":25,"duration":0}"#).unwrap();
        assert_eq!(
            (config.step, config.speed, config.duration),
            (0.01, 10.0, 1.0)
        );
    }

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
