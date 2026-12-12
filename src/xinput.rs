//! X11 backend.
//!
//! Raw XI2 events keep the physical button number even after the normal
//! mapping is disabled, so Thumbwheel listens with `xinput test-xi2`, maps
//! buttons 8 and 9 to nothing, and emits correctly labelled wheel clicks with
//! `xdotool`. The original button map is restored on exit.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use crate::repeat::ScrollRepeater;
use crate::settings::Settings;
use crate::stop::StopSignal;

#[derive(Debug, PartialEq, Eq)]
pub struct RawButtonEvent {
    pub device_id: String,
    pub button: u32,
    pub pressed: bool,
}

/// Turns the line-oriented output of `xinput test-xi2` into button events.
#[derive(Default)]
pub struct RawButtonParser {
    in_button: bool,
    pressed: bool,
    device: String,
}

impl RawButtonParser {
    pub fn consume(&mut self, line: &str) -> Option<RawButtonEvent> {
        if line.starts_with("EVENT type ") {
            self.pressed = line.contains("(RawButtonPress)");
            self.in_button = self.pressed || line.contains("(RawButtonRelease)");
            self.device.clear();
            return None;
        }
        if !self.in_button {
            return None;
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("device:") {
            // "device: 2 (10)": the source device is in parentheses.
            let inner = rest.split_once('(')?.1.split_once(')')?.0;
            if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                self.device = inner.to_string();
            }
            return None;
        }
        let detail = trimmed.strip_prefix("detail:")?.trim();
        if self.device.is_empty() {
            return None;
        }
        let button = detail.parse().ok()?;
        Some(RawButtonEvent {
            device_id: self.device.clone(),
            button,
            pressed: self.pressed,
        })
    }
}

/// A pointer listed by `xinput list --short`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XInputPointer {
    pub id: String,
    pub name: String,
}

/// Parses slave pointers out of `xinput list --short`, skipping XTEST.
pub fn parse_pointer_list(output: &str) -> Vec<XInputPointer> {
    output
        .lines()
        .filter(|line| !line.contains("XTEST") && line.contains("[slave  pointer"))
        .filter_map(|line| {
            let (before, after) = line.split_once("id=")?;
            let id: String = after.chars().take_while(char::is_ascii_digit).collect();
            if id.is_empty() {
                return None;
            }
            let name = before
                .trim_start_matches(|c: char| !c.is_alphanumeric())
                .trim()
                .to_string();
            Some(XInputPointer { id, name })
        })
        .collect()
}

fn run_output(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("run {program}: {e}"))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        return Err(text.trim().to_string());
    }
    Ok(text)
}

fn get_button_map(id: &str) -> Result<Vec<String>, String> {
    run_output("xinput", &["get-button-map", id])
        .map(|out| out.split_whitespace().map(str::to_string).collect())
        .map_err(|e| format!("read XInput button map for device {id}: {e}"))
}

fn set_button_map(id: &str, mapping: &[String]) -> Result<(), String> {
    let mut args = vec!["set-button-map", id];
    args.extend(mapping.iter().map(String::as_str));
    run_output("xinput", &args)
        .map(|_| ())
        .map_err(|e| format!("set XInput button map for device {id}: {e}"))
}

/// Pointers that have at least nine buttons, i.e. side buttons.
pub fn list_side_button_mice() -> Result<Vec<XInputPointer>, String> {
    let output = run_output("xinput", &["list", "--short"])
        .map_err(|e| format!("list XInput devices: {e}"))?;
    Ok(parse_pointer_list(&output)
        .into_iter()
        .filter(|p| get_button_map(&p.id).is_ok_and(|m| m.len() >= 9))
        .collect())
}

fn choose_mouse(requested: &str) -> Result<(String, Vec<String>), String> {
    if !requested.is_empty() {
        let mapping = get_button_map(requested)?;
        if mapping.len() < 9 {
            return Err(format!(
                "XInput device {requested} has only {} buttons; expected at least 9",
                mapping.len()
            ));
        }
        return Ok((requested.to_string(), mapping));
    }
    let mice = list_side_button_mice()?;
    match mice.as_slice() {
        [] => Err("no XInput pointer with side buttons was found".into()),
        [only] => Ok((only.id.clone(), get_button_map(&only.id)?)),
        many => Err(format!(
            "multiple XInput mice have side buttons (IDs {}); choose one in Settings or with -xid",
            many.iter()
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Finds an executable on `$PATH`.
pub fn look_path(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::var_os("PATH")?
        .to_str()?
        .split(':')
        .map(|dir| PathBuf::from(if dir.is_empty() { "." } else { dir }).join(name))
        .find(|path| {
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn require(name: &str, why: &str) -> Result<PathBuf, String> {
    look_path(name).ok_or_else(|| format!("XInput backend requires {name}{why}"))
}

fn emit_wheel(xdotool: &PathBuf, button: u32, steps: u32) -> Result<(), String> {
    let output = Command::new(xdotool)
        .args([
            "click",
            "--repeat",
            &steps.to_string(),
            "--delay",
            "0",
            &button.to_string(),
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("emit X11 wheel event: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "emit X11 wheel event: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

enum Message {
    Button(RawButtonEvent),
    CaptureEnded(Option<String>),
    RepeatFailed(String),
    Stop,
}

/// Restores the button map and stops the capture process however `run` exits.
struct Restore {
    id: String,
    original: Vec<String>,
    capture: Child,
    mapped: bool,
}

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = self.capture.kill();
        let _ = self.capture.wait();
        if self.mapped
            && let Err(error) = set_button_map(&self.id, &self.original)
        {
            eprintln!("warning: could not restore original mapping: {error}");
        }
    }
}

pub fn run(settings: &Settings, stop: &StopSignal) -> Result<(), String> {
    let (id, original) = choose_mouse(&settings.xinput_device_id)?;
    let xinput = require("xinput", "")?;
    let xdotool = require("xdotool", " (or use the evdev backend)")?;
    let stdbuf = require("stdbuf", " (or use the evdev backend)")?;
    let (hold_delay, repeat_interval) = settings.durations()?;

    // Listen before changing the map so there is no window where a side
    // button can still trigger browser Back/Forward.
    let mut capture = Command::new(stdbuf)
        .arg("-oL")
        .arg(xinput)
        .args(["test-xi2", "--root"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("start XInput event capture: {e}"))?;
    let stdout = capture.stdout.take().expect("piped stdout");
    let mut stderr = capture.stderr.take().expect("piped stderr");
    let stderr_reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut text);
        text
    });
    let mut restore = Restore {
        id: id.clone(),
        original: original.clone(),
        capture,
        mapped: false,
    };

    let mut mapping = original;
    mapping[7] = "0".into();
    mapping[8] = "0".into();
    set_button_map(&id, &mapping)?;
    restore.mapped = true;

    let (tx, rx) = mpsc::channel::<Message>();

    let reader_tx = tx.clone();
    thread::spawn(move || {
        let mut parser = RawButtonParser::default();
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let ended = loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break None,
                Ok(_) => {
                    if let Some(event) = parser.consume(line.trim_end_matches('\n'))
                        && reader_tx.send(Message::Button(event)).is_err()
                    {
                        return;
                    }
                }
                Err(error) => break Some(error.to_string()),
            }
        };
        let _ = reader_tx.send(Message::CaptureEnded(ended));
    });

    // Wakes the loop on stop. `finished` releases this thread when `run`
    // returns for any other reason.
    let finished = StopSignal::new().map_err(|e| format!("create stop signal: {e}"))?;
    let watcher_tx = tx.clone();
    let watcher_stop = stop.clone();
    let watcher_finished = finished.clone();
    thread::spawn(move || {
        crate::stop::wait_any(&[&watcher_stop, &watcher_finished]);
        let _ = watcher_tx.send(Message::Stop);
    });
    let _release_watcher = Finished(finished);

    let steps = settings.steps;
    let repeat_tx = tx.clone();
    let repeater = ScrollRepeater::new(
        hold_delay,
        repeat_interval,
        move |direction| emit_wheel(&xdotool, if direction > 0 { 4 } else { 5 }, steps),
        move |error| {
            let _ = repeat_tx.send(Message::RepeatFailed(error));
        },
    );
    drop(tx);

    for message in rx {
        match message {
            Message::Stop => return Ok(()),
            Message::RepeatFailed(error) => return Err(error),
            Message::CaptureEnded(error) => {
                if stop.is_stopped() {
                    return Ok(());
                }
                if let Some(error) = error {
                    return Err(format!("read XInput events: {error}"));
                }
                let _ = restore.capture.kill();
                let _ = restore.capture.wait();
                let stderr = stderr_reader.join().unwrap_or_default();
                return Err(capture_failure(&stderr));
            }
            Message::Button(event) => {
                if event.device_id != id || !(event.button == 8 || event.button == 9) {
                    continue;
                }
                let mut direction = if event.button == 9 { -1 } else { 1 };
                if settings.reverse {
                    direction = -direction;
                }
                repeater.set(direction, event.pressed);
            }
        }
    }
    Ok(())
}

/// Explains why `xinput test-xi2` exited.
fn capture_failure(stderr: &str) -> String {
    if stderr.contains("BadAccess") {
        // X11 lets only one client select button presses on the root window.
        return "another program is already capturing mouse buttons; \
                is Thumbwheel already running?"
            .into();
    }
    match stderr.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(first) => format!("capture XInput events: {first}"),
        None => "capture XInput events: event listener stopped unexpectedly".into(),
    }
}

/// Signals its `StopSignal` when dropped.
struct Finished(StopSignal);

impl Drop for Finished {
    fn drop(&mut self) {
        self.0.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(lines: &[&str]) -> Vec<Option<RawButtonEvent>> {
        let mut parser = RawButtonParser::default();
        lines.iter().map(|line| parser.consume(line)).collect()
    }

    #[test]
    fn parses_press() {
        let results = feed(&[
            "EVENT type 15 (RawButtonPress)",
            "    device: 2 (10)",
            "    time: 12345",
            "    detail: 8",
        ]);
        assert!(results[..3].iter().all(Option::is_none));
        assert_eq!(
            results[3],
            Some(RawButtonEvent {
                device_id: "10".into(),
                button: 8,
                pressed: true
            })
        );
    }

    #[test]
    fn parses_release() {
        let results = feed(&[
            "EVENT type 16 (RawButtonRelease)",
            "    device: 2 (10)",
            "    detail: 9",
        ]);
        assert_eq!(
            results[2],
            Some(RawButtonEvent {
                device_id: "10".into(),
                button: 9,
                pressed: false
            })
        );
    }

    #[test]
    fn ignores_other_events() {
        let results = feed(&[
            "EVENT type 17 (RawMotion)",
            "    device: 2 (10)",
            "    detail: 0",
        ]);
        assert!(results.iter().all(Option::is_none));
    }

    #[test]
    fn explains_capture_failures() {
        let busy =
            "X Error of failed request:  BadAccess (attempt to access private resource denied)\n";
        assert!(capture_failure(busy).contains("already running"));
        assert_eq!(
            capture_failure("\nUnable to connect to X server\n"),
            "capture XInput events: Unable to connect to X server"
        );
        assert!(capture_failure("").contains("stopped unexpectedly"));
    }

    #[test]
    fn parses_pointer_list() {
        let output = "\
⎡ Virtual core pointer                    \tid=2\t[master pointer  (3)]
⎜   ↳ Virtual core XTEST pointer              \tid=4\t[slave  pointer  (2)]
⎜   ↳ Logitech G502 HERO Gaming Mouse         \tid=10\t[slave  pointer  (2)]
⎜   ↳ ELAN Touchpad                           \tid=12\t[slave  pointer  (2)]
⎣ Virtual core keyboard                   \tid=3\t[master keyboard (2)]
    ↳ AT Translated Set 2 keyboard            \tid=13\t[slave  keyboard (3)]";
        assert_eq!(
            parse_pointer_list(output),
            vec![
                XInputPointer {
                    id: "10".into(),
                    name: "Logitech G502 HERO Gaming Mouse".into()
                },
                XInputPointer {
                    id: "12".into(),
                    name: "ELAN Touchpad".into()
                },
            ]
        );
    }
}
