mod cli;
mod controller;
mod duration;
mod evdev;
mod repeat;
mod settings;
mod stop;
mod ui;
mod xinput;

use std::sync::atomic::{AtomicI32, Ordering};

use controller::Controller;
use stop::StopSignal;

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut settings = settings::load()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = cli::parse(&args, &mut settings).map_err(|e| format!("{e}\n\n{}", cli::USAGE))?;
    if options.help {
        print!("{}", cli::USAGE);
        return Ok(());
    }
    settings.validate()?;
    if options.no_tray {
        return run_without_desktop(settings);
    }
    ui::run(settings, options.minimized)
}

/// Runs in the terminal until Ctrl+C, SIGTERM or SIGHUP.
fn run_without_desktop(settings: settings::Settings) -> Result<(), String> {
    let interrupted = on_termination_signal()?;
    let controller = Controller::new(|_| {});
    controller.start(settings)?;

    let stopper = controller.clone();
    std::thread::spawn(move || {
        interrupted.wait();
        stopper.stop();
    });
    match controller.wait() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// eventfd written by the signal handler; -1 until installed.
static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn handle_signal(_: libc::c_int) {
    let fd = SIGNAL_FD.load(Ordering::SeqCst);
    if fd >= 0 {
        let one: u64 = 1;
        // SAFETY: write(2) is async-signal-safe; the buffer is a valid u64.
        unsafe { libc::write(fd, (&one as *const u64).cast(), 8) };
    }
}

/// Returns a signal that stops when the process receives SIGINT, SIGTERM or
/// SIGHUP. The handler only pokes an eventfd; a thread turns that into `stop`.
fn on_termination_signal() -> Result<StopSignal, String> {
    let raw = StopSignal::new().map_err(|e| format!("create stop signal: {e}"))?;
    let result = StopSignal::new().map_err(|e| format!("create stop signal: {e}"))?;
    SIGNAL_FD.store(raw.fd(), Ordering::SeqCst);
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: installs an async-signal-safe handler with an empty mask.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handle_signal as *const () as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(format!(
                    "install signal handler: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
    }
    let forward = result.clone();
    std::thread::spawn(move || {
        let mut pollfd = libc::pollfd {
            fd: raw.fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            // SAFETY: one valid pollfd.
            let ready = unsafe { libc::poll(&mut pollfd, 1, -1) };
            if ready > 0 {
                break;
            }
        }
        forward.stop();
        // `raw` stays alive in this thread so the handler's fd remains valid.
        std::mem::forget(raw);
    });
    Ok(result)
}
