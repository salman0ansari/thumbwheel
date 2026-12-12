//! Stored settings and the XDG autostart entry.
//!
//! The JSON layout matches the Go version, so an existing
//! `$XDG_CONFIG_HOME/thumbwheel/settings.json` loads unchanged.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::duration;

const APP_DIRECTORY: &str = "thumbwheel";

/// Which input layer Thumbwheel listens to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// XInput on X11 when `xinput` is installed, otherwise evdev.
    #[default]
    Auto,
    /// X11 raw button events, rewritten with XTEST wheel clicks.
    Xinput,
    /// A grabbed evdev device relayed through a uinput virtual mouse.
    Evdev,
}

impl Backend {
    pub const ALL: [Backend; 3] = [Backend::Auto, Backend::Xinput, Backend::Evdev];

    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Auto => "auto",
            Backend::Xinput => "xinput",
            Backend::Evdev => "evdev",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Backend::Auto => "Automatic",
            Backend::Xinput => "XInput",
            Backend::Evdev => "evdev",
        }
    }

    pub fn parse(value: &str) -> Result<Self, String> {
        Backend::ALL
            .into_iter()
            .find(|backend| backend.as_str() == value)
            .ok_or_else(|| "backend must be auto, xinput, or evdev".to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub backend: Backend,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub xinput_device_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_path: String,
    pub steps: u32,
    #[serde(default)]
    pub reverse: bool,
    pub hold_delay: String,
    pub repeat_interval: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            backend: Backend::Auto,
            xinput_device_id: String::new(),
            device_path: String::new(),
            steps: 1,
            reverse: false,
            hold_delay: "300ms".into(),
            repeat_interval: "60ms".into(),
        }
    }
}

impl Settings {
    /// The hold delay and repeat interval as durations.
    pub fn durations(&self) -> Result<(Duration, Duration), String> {
        let hold =
            duration::parse(&self.hold_delay).map_err(|e| format!("invalid hold delay: {e}"))?;
        let repeat = duration::parse(&self.repeat_interval)
            .map_err(|e| format!("invalid repeat interval: {e}"))?;
        Ok((hold, repeat))
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1..=100).contains(&self.steps) {
            return Err("steps must be between 1 and 100".into());
        }
        let (_, repeat) = self.durations()?;
        if repeat.is_zero() {
            return Err("repeat interval must be greater than zero".into());
        }
        Ok(())
    }
}

/// `$XDG_CONFIG_HOME`, or `~/.config`, as Go's `os.UserConfigDir` finds it.
fn user_config_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(dir);
        if dir.is_absolute() {
            return Ok(dir);
        }
        return Err("find configuration directory: $XDG_CONFIG_HOME is a relative path".into());
    }
    match std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        Some(home) => Ok(PathBuf::from(home).join(".config")),
        None => {
            Err("find configuration directory: neither $XDG_CONFIG_HOME nor $HOME is set".into())
        }
    }
}

pub fn settings_path() -> Result<PathBuf, String> {
    Ok(user_config_dir()?.join(APP_DIRECTORY).join("settings.json"))
}

pub fn load() -> Result<Settings, String> {
    let path = settings_path()?;
    let contents = match fs::read(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(error) => return Err(format!("read settings: {error}")),
    };
    let stored: Settings =
        serde_json::from_slice(&contents).map_err(|e| format!("read settings: {e}"))?;
    stored
        .validate()
        .map_err(|e| format!("read settings: {e}"))?;
    Ok(stored)
}

pub fn save(settings: &Settings) -> Result<(), String> {
    settings.validate()?;
    let path = settings_path()?;
    create_private_dir(path.parent().expect("settings path has a parent"))
        .map_err(|e| format!("create configuration directory: {e}"))?;
    let mut contents =
        serde_json::to_vec_pretty(settings).map_err(|e| format!("encode settings: {e}"))?;
    contents.push(b'\n');
    write_private(&path, &contents).map_err(|e| format!("save settings: {e}"))
}

pub fn autostart_path() -> Result<PathBuf, String> {
    Ok(user_config_dir()?
        .join("autostart")
        .join("thumbwheel.desktop"))
}

pub fn autostart_enabled() -> Result<bool, String> {
    match fs::metadata(autostart_path()?) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("check autostart: {error}")),
    }
}

/// Quotes a value for a desktop entry `Exec=` line when it needs quoting.
pub fn desktop_argument(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".into();
    }
    const SPECIAL: &str = " \t\n\\\"'`$&;|<>*?()[]{}";
    if !value.contains(|c| SPECIAL.contains(c)) {
        return value.into();
    }
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let path = autostart_path()?;
    if !enabled {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("disable autostart: {error}")),
        };
    }

    let executable =
        std::env::current_exe().map_err(|e| format!("find executable for autostart: {e}"))?;
    create_private_dir(path.parent().expect("autostart path has a parent"))
        .map_err(|e| format!("create autostart directory: {e}"))?;
    let contents = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Thumbwheel\n\
         Comment=Turn mouse side buttons into scrolling\n\
         Exec={} --minimized\n\
         Terminal=false\n",
        desktop_argument(&executable.to_string_lossy())
    );
    write_private(&path, contents.as_bytes()).map_err(|e| format!("enable autostart: {e}"))
}

fn create_private_dir(path: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

fn write_private(path: &std::path::Path, contents: &[u8]) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that change `XDG_CONFIG_HOME` hold this lock.
    pub static ENV_LOCK: Mutex<()> = Mutex::new(());

    pub fn temp_config_home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("thumbwheel-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_round_trip_and_autostart() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let home = temp_config_home("roundtrip");
        // SAFETY: ENV_LOCK serialises every test that touches the environment.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &home) };

        let want = Settings {
            backend: Backend::Evdev,
            device_path: "/dev/input/event7".into(),
            steps: 3,
            reverse: true,
            hold_delay: "150ms".into(),
            repeat_interval: "40ms".into(),
            ..Settings::default()
        };
        save(&want).unwrap();
        assert_eq!(load().unwrap(), want);

        set_autostart(true).unwrap();
        assert!(autostart_enabled().unwrap());
        let contents = fs::read_to_string(autostart_path().unwrap()).unwrap();
        assert!(
            contents.contains("Exec=") && contents.contains("--minimized"),
            "{contents}"
        );

        set_autostart(false).unwrap();
        assert!(!autostart_path().unwrap().exists());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn reads_settings_written_by_go_version() {
        let json = r#"{
  "backend": "xinput",
  "xinput_device_id": "10",
  "steps": 2,
  "reverse": false,
  "hold_delay": "300ms",
  "repeat_interval": "60ms"
}"#;
        let parsed: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.backend, Backend::Xinput);
        assert_eq!(parsed.xinput_device_id, "10");
        assert_eq!(parsed.device_path, "");
        parsed.validate().unwrap();
    }

    #[test]
    fn validation() {
        let mut s = Settings::default();
        s.validate().unwrap();
        s.steps = 0;
        assert!(s.validate().is_err());
        s.steps = 101;
        assert!(s.validate().is_err());
        s.steps = 1;
        s.repeat_interval = "0s".into();
        assert!(s.validate().is_err());
        s.repeat_interval = "nope".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn desktop_arguments() {
        assert_eq!(
            desktop_argument("/usr/local/bin/thumbwheel"),
            "/usr/local/bin/thumbwheel"
        );
        assert_eq!(
            desktop_argument("/home/me/My Apps/thumbwheel"),
            "\"/home/me/My Apps/thumbwheel\""
        );
        assert_eq!(desktop_argument("thumb\"wheel"), "\"thumb\\\"wheel\"");
        assert_eq!(desktop_argument(""), "\"\"");
    }
}
