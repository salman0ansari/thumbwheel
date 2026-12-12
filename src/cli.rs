//! Command-line flags, compatible with the Go version's `flag` syntax:
//! `-steps 3`, `--steps=3`, and `-reverse` all work.

use crate::duration;
use crate::settings::{Backend, Settings};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub no_tray: bool,
    pub minimized: bool,
    pub help: bool,
}

pub const USAGE: &str = "\
Usage: thumbwheel [flags]

Turn a mouse's side buttons into scrolling. Without flags, opens the
settings window and a tray icon.

Flags:
  -backend auto|xinput|evdev  input backend (default auto)
  -xid ID                     XInput device ID (auto-detected if unique)
  -device PATH                evdev mouse device (auto-detected if unique)
  -steps N                    wheel steps per side-button click (1-100)
  -reverse                    swap the up and down directions
  -hold-delay DURATION        delay before a held button repeats, e.g. 300ms
  -repeat-interval DURATION   delay between repeats while held, e.g. 60ms
  -no-tray                    run in the terminal without the desktop interface
  -minimized                  start hidden (used by autostart)
  -h, -help                   show this help
";

/// Applies flags on top of `settings`.
pub fn parse(args: &[String], settings: &mut Settings) -> Result<Options, String> {
    let mut options = Options::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if arg == "--" {
            break;
        }
        let Some(flag) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-')) else {
            return Err(format!("unexpected argument {arg:?}"));
        };
        let (name, inline) = match flag.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (flag, None),
        };

        let boolean = |inline: &Option<String>| -> Result<bool, String> {
            match inline.as_deref() {
                None | Some("true" | "1" | "t" | "T" | "TRUE" | "True") => Ok(true),
                Some("false" | "0" | "f" | "F" | "FALSE" | "False") => Ok(false),
                Some(other) => Err(format!("invalid boolean value {other:?} for -{name}")),
            }
        };
        let mut value = || -> Result<String, String> {
            if let Some(value) = &inline {
                return Ok(value.clone());
            }
            let value = args
                .get(index)
                .ok_or_else(|| format!("flag needs an argument: -{name}"))?;
            index += 1;
            Ok(value.clone())
        };

        match name {
            "backend" => settings.backend = Backend::parse(&value()?)?,
            "xid" => settings.xinput_device_id = value()?,
            "device" => settings.device_path = value()?,
            "steps" => {
                let text = value()?;
                settings.steps = text
                    .parse()
                    .map_err(|_| format!("invalid value {text:?} for -steps"))?;
            }
            "reverse" => settings.reverse = boolean(&inline)?,
            "hold-delay" => settings.hold_delay = normalized_duration(&value()?, name)?,
            "repeat-interval" => settings.repeat_interval = normalized_duration(&value()?, name)?,
            "no-tray" => options.no_tray = boolean(&inline)?,
            "minimized" => options.minimized = boolean(&inline)?,
            "h" | "help" => options.help = true,
            other => return Err(format!("flag provided but not defined: -{other}")),
        }
    }
    Ok(options)
}

fn normalized_duration(text: &str, name: &str) -> Result<String, String> {
    duration::parse(text)
        .map(duration::format)
        .map_err(|e| format!("invalid value for -{name}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<(Options, Settings), String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut settings = Settings::default();
        parse(&args, &mut settings).map(|options| (options, settings))
    }

    #[test]
    fn go_style_flags() {
        let (options, settings) = run(&[
            "-backend",
            "evdev",
            "--steps=3",
            "-reverse",
            "-hold-delay",
            "0.25s",
            "-repeat-interval=50ms",
            "-no-tray",
            "-device",
            "/dev/input/event4",
        ])
        .unwrap();
        assert!(options.no_tray && !options.minimized);
        assert_eq!(settings.backend, Backend::Evdev);
        assert_eq!(settings.steps, 3);
        assert!(settings.reverse);
        assert_eq!(settings.hold_delay, "250ms");
        assert_eq!(settings.repeat_interval, "50ms");
        assert_eq!(settings.device_path, "/dev/input/event4");
    }

    #[test]
    fn errors() {
        assert!(run(&["-bogus"]).is_err());
        assert!(run(&["-steps"]).is_err());
        assert!(run(&["-steps", "many"]).is_err());
        assert!(run(&["-backend", "wayland"]).is_err());
        assert!(run(&["-hold-delay", "5"]).is_err());
        assert!(run(&["stray"]).is_err());
    }

    #[test]
    fn booleans() {
        assert!(!run(&["-reverse=false"]).unwrap().1.reverse);
        assert!(run(&["--minimized"]).unwrap().0.minimized);
    }
}
