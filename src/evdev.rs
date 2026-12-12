//! evdev/uinput backend, which also works on Wayland.
//!
//! The physical mouse is grabbed so no one else sees its events, and every
//! event except the side buttons is relayed through a uinput virtual mouse.
//! Side buttons become wheel events.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::repeat::ScrollRepeater;
use crate::settings::Settings;
use crate::stop::StopSignal;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const REL_X: u16 = 0x00;
const REL_WHEEL: u16 = 0x08;
const BTN_LEFT: u16 = 0x110;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;
const BTN_FORWARD: u16 = 0x115;
const BTN_BACK: u16 = 0x116;
const BTN_TASK: u16 = 0x117;
const BUS_USB: u16 = 0x03;

const EVIOCGRAB: libc::c_ulong = 0x4004_4590;
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_SET_RELBIT: libc::c_ulong = 0x4004_5566;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

#[repr(C)]
#[derive(Clone, Copy)]
struct InputEvent {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}

impl InputEvent {
    fn new(kind: u16, code: u16, value: i32) -> Self {
        let mut time = libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        // SAFETY: valid out-pointer; a null timezone is allowed.
        unsafe { libc::gettimeofday(&mut time, std::ptr::null_mut()) };
        InputEvent {
            time,
            kind,
            code,
            value,
        }
    }
}

/// The legacy `uinput_user_dev` structure, still supported by the kernel.
#[repr(C)]
struct UinputUserDev {
    name: [u8; 80],
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
    ff_effects_max: u32,
    absmax: [i32; 64],
    absmin: [i32; 64],
    absfuzz: [i32; 64],
    absflat: [i32; 64],
}

fn bytes_of<T>(value: &T) -> &[u8] {
    // SAFETY: T is a plain repr(C) struct of integers; any byte view is valid.
    unsafe { std::slice::from_raw_parts((value as *const T).cast(), size_of::<T>()) }
}

fn ioctl(file: &File, request: libc::c_ulong, value: libc::c_ulong) -> io::Result<()> {
    // SAFETY: every request used here takes an integer argument.
    if unsafe { libc::ioctl(file.as_raw_fd(), request as _, value) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn is_up_button(code: u16) -> bool {
    code == BTN_SIDE || code == BTN_BACK
}

fn is_down_button(code: u16) -> bool {
    code == BTN_EXTRA || code == BTN_FORWARD
}

/// A uinput mouse, destroyed when dropped.
struct VirtualMouse {
    file: Mutex<File>,
}

impl VirtualMouse {
    fn create() -> Result<Self, String> {
        let file = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map_err(|e| format!("open /dev/uinput: {e}"))?;

        for kind in [EV_SYN, EV_KEY, EV_REL] {
            ioctl(&file, UI_SET_EVBIT, kind.into())
                .map_err(|e| format!("enable event type {kind}: {e}"))?;
        }
        for code in BTN_LEFT..=BTN_TASK {
            ioctl(&file, UI_SET_KEYBIT, code.into())
                .map_err(|e| format!("enable button {code:#x}: {e}"))?;
        }
        // Standard relative axes plus the high-resolution wheel axes.
        for code in REL_X..=0x0c {
            ioctl(&file, UI_SET_RELBIT, code.into())
                .map_err(|e| format!("enable relative axis {code:#x}: {e}"))?;
        }

        let mut device = UinputUserDev {
            name: [0; 80],
            bustype: BUS_USB,
            vendor: 0x1209,
            product: 0xB751,
            version: 1,
            ff_effects_max: 0,
            absmax: [0; 64],
            absmin: [0; 64],
            absfuzz: [0; 64],
            absflat: [0; 64],
        };
        let name = b"thumbwheel virtual mouse";
        device.name[..name.len()].copy_from_slice(name);
        (&file)
            .write_all(bytes_of(&device))
            .map_err(|e| format!("configure virtual mouse: {e}"))?;
        ioctl(&file, UI_DEV_CREATE, 0).map_err(|e| format!("create virtual mouse: {e}"))?;

        // Let udev/libinput notice the new device before the physical one is
        // grabbed, which avoids a brief loss of pointer input.
        thread::sleep(Duration::from_millis(250));
        Ok(VirtualMouse {
            file: Mutex::new(file),
        })
    }

    fn write(&self, events: &[InputEvent]) -> io::Result<()> {
        let mut file = self.file.lock().unwrap_or_else(|p| p.into_inner());
        for event in events {
            file.write_all(bytes_of(event))?;
        }
        Ok(())
    }

    fn scroll(&self, delta: i32) -> io::Result<()> {
        self.write(&[
            InputEvent::new(EV_REL, REL_WHEEL, delta),
            InputEvent::new(EV_SYN, 0, 0),
        ])
    }
}

impl Drop for VirtualMouse {
    fn drop(&mut self) {
        let file = self.file.lock().unwrap_or_else(|p| p.into_inner());
        let _ = ioctl(&file, UI_DEV_DESTROY, 0);
    }
}

/// Releases the evdev grab when dropped.
struct Grab<'a>(&'a File);

impl Drop for Grab<'_> {
    fn drop(&mut self) {
        let _ = ioctl(self.0, EVIOCGRAB, 0);
    }
}

/// Mouse event devices under `/dev/input/by-id`, or `by-path` if there are none.
pub fn candidate_devices() -> Vec<PathBuf> {
    for dir in ["/dev/input/by-id", "/dev/input/by-path"] {
        let mut seen = std::collections::HashSet::new();
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with("-event-mouse"))
            })
            .filter(|path| fs::canonicalize(path).is_ok_and(|real| seen.insert(real)))
            .collect();
        if !found.is_empty() {
            found.sort();
            return found;
        }
    }
    Vec::new()
}

/// A readable name for a `by-id` path, e.g. "Logitech G502 HERO".
pub fn device_label(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let trimmed = name
        .trim_start_matches("usb-")
        .trim_start_matches("platform-")
        .trim_end_matches("-event-mouse");
    // Drop an interface suffix ("-if01") and a trailing serial number.
    let base = match trimmed.rsplit_once("-if") {
        Some((head, tail)) if tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => trimmed,
    };
    let base = match base.rsplit_once('_') {
        Some((head, tail))
            if tail.len() >= 6
                && tail.bytes().any(|b| b.is_ascii_digit())
                && tail.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            head
        }
        _ => base,
    };
    // Some devices start with their USB vendor ID ("18f8_USB_GAMING_MOUSE").
    let base = match base.split_once('_') {
        Some((head, tail)) if head.len() == 4 && head.bytes().all(|b| b.is_ascii_hexdigit()) => {
            tail
        }
        _ => base,
    };
    base.replace('_', " ")
}

fn choose_device(requested: &str) -> Result<PathBuf, String> {
    if !requested.is_empty() {
        return Ok(requested.into());
    }
    let candidates = candidate_devices();
    match candidates.as_slice() {
        [] => Err(
            "no mouse found; choose its event device in Settings or with -device /dev/input/eventN"
                .into(),
        ),
        [only] => Ok(only.clone()),
        many => Err(format!(
            "multiple mice found; choose one in Settings or with -device:\n  {}",
            many.iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join("\n  ")
        )),
    }
}

pub fn run(settings: &Settings, stop: &StopSignal) -> Result<(), String> {
    let device_path = choose_device(&settings.device_path)?;
    let mut source =
        File::open(&device_path).map_err(|e| format!("open {}: {e}", device_path.display()))?;
    let (hold_delay, repeat_interval) = settings.durations()?;

    let virtual_mouse = Arc::new(VirtualMouse::create()?);
    ioctl(&source, EVIOCGRAB, 1).map_err(|e| format!("grab {}: {e}", device_path.display()))?;
    let grabbed = source
        .try_clone()
        .map_err(|e| format!("grab {}: {e}", device_path.display()))?;
    let _grab = Grab(&grabbed);

    let failure: Arc<Mutex<Option<String>>> = Arc::default();
    let steps = settings.steps as i32;
    let emitter = Arc::clone(&virtual_mouse);
    let failed = Arc::clone(&failure);
    // The repeater reports its failure through `failure` and wakes the loop
    // below by stopping `wake`.
    let wake = StopSignal::new().map_err(|e| format!("create stop signal: {e}"))?;
    let waker = wake.clone();
    let repeater = ScrollRepeater::new(
        hold_delay,
        repeat_interval,
        move |direction| {
            emitter
                .scroll(direction * steps)
                .map_err(|e| format!("write scroll event: {e}"))
        },
        move |error| {
            *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(error);
            waker.stop();
        },
    );

    const EVENT_SIZE: usize = size_of::<InputEvent>();
    let mut buffer = [0u8; EVENT_SIZE * 64];
    let mut pending = 0usize;
    loop {
        let mut pollfds = [
            libc::pollfd {
                fd: source.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: stop.fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: wake.fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: valid array of three pollfds.
        let ready = unsafe { libc::poll(pollfds.as_mut_ptr(), 3, -1) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("wait for mouse events: {error}"));
        }
        if stop.is_stopped() {
            return Ok(());
        }
        if wake.is_stopped() {
            let error = failure.lock().unwrap_or_else(|p| p.into_inner()).take();
            return Err(error.unwrap_or_else(|| "scroll repeater stopped".into()));
        }
        if pollfds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
            && pollfds[0].revents & libc::POLLIN == 0
        {
            return Err(format!(
                "read mouse events: {} was disconnected",
                device_path.display()
            ));
        }
        if pollfds[0].revents & libc::POLLIN == 0 {
            continue;
        }

        let read = match source.read(&mut buffer[pending..]) {
            Ok(0) => return Err("read mouse events: device closed".into()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("read mouse events: {e}")),
        };
        pending += read;
        let complete = pending / EVENT_SIZE * EVENT_SIZE;
        for chunk in buffer[..complete].as_chunks::<EVENT_SIZE>().0 {
            // SAFETY: `chunk` is exactly one InputEvent; read_unaligned copes
            // with the byte buffer's alignment.
            let event: InputEvent = unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast()) };
            if event.kind == EV_KEY && (is_up_button(event.code) || is_down_button(event.code)) {
                // Swallow press, release and hardware repeat; the repeater
                // emits complete wheel frames instead.
                let mut direction = if is_down_button(event.code) { -1 } else { 1 };
                if settings.reverse {
                    direction = -direction;
                }
                match event.value {
                    1 => _ = repeater.set(direction, true),
                    0 => _ = repeater.set(direction, false),
                    _ => {}
                }
                continue;
            }
            // Relay only the event types the virtual mouse declares; EV_MSC
            // scan metadata is dropped.
            if matches!(event.kind, EV_SYN | EV_KEY | EV_REL) {
                virtual_mouse
                    .write(&[event])
                    .map_err(|e| format!("relay mouse event: {e}"))?;
            }
        }
        buffer.copy_within(complete..pending, 0);
        pending -= complete;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_the_kernel() {
        assert_eq!(size_of::<InputEvent>(), 24);
        assert_eq!(size_of::<UinputUserDev>(), 1116);
    }

    #[test]
    fn side_buttons() {
        assert!(is_up_button(BTN_SIDE) && is_up_button(BTN_BACK));
        assert!(is_down_button(BTN_EXTRA) && is_down_button(BTN_FORWARD));
        assert!(!is_up_button(BTN_LEFT) && !is_down_button(BTN_LEFT));
    }

    #[test]
    fn device_labels() {
        let path = Path::new(
            "/dev/input/by-id/usb-Logitech_G502_HERO_Gaming_Mouse_0E6D395D3333-event-mouse",
        );
        assert_eq!(device_label(path), "Logitech G502 HERO Gaming Mouse");
        let path = Path::new("/dev/input/by-id/usb-18f8_USB_GAMING_MOUSE-event-mouse");
        assert_eq!(device_label(path), "USB GAMING MOUSE");
        let path = Path::new("/dev/input/by-id/usb-Razer_Razer_Viper-if02-event-mouse");
        assert_eq!(device_label(path), "Razer Razer Viper");
    }
}
