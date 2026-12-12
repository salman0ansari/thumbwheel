//! Starts and stops the scrolling backend on a background thread and reports
//! its state.

use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use crate::settings::{Backend, Settings};
use crate::stop::StopSignal;
use crate::{evdev, xinput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Starting,
    Running,
    Stopping,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    /// Why the backend last stopped on its own, if it failed.
    pub error: Option<String>,
}

type Listener = Box<dyn Fn(Status) + Send + Sync>;

struct Inner {
    state: State,
    error: Option<String>,
    stop: Option<StopSignal>,
}

struct Shared {
    inner: Mutex<Inner>,
    stopped: Condvar,
    listener: Listener,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Called with the lock held so listeners see updates in order.
    fn notify(&self, inner: &Inner) {
        (self.listener)(Status {
            state: inner.state,
            error: inner.error.clone(),
        });
    }
}

#[derive(Clone)]
pub struct Controller {
    shared: Arc<Shared>,
}

impl Controller {
    /// `listener` runs on whichever thread changed the state; keep it short.
    pub fn new(listener: impl Fn(Status) + Send + Sync + 'static) -> Self {
        Controller {
            shared: Arc::new(Shared {
                inner: Mutex::new(Inner {
                    state: State::Stopped,
                    error: None,
                    stop: None,
                }),
                stopped: Condvar::new(),
                listener: Box::new(listener),
            }),
        }
    }

    pub fn status(&self) -> Status {
        let inner = self.shared.lock();
        Status {
            state: inner.state,
            error: inner.error.clone(),
        }
    }

    pub fn start(&self, settings: Settings) -> Result<(), String> {
        settings.validate()?;
        let stop = StopSignal::new().map_err(|e| format!("create stop signal: {e}"))?;
        {
            let mut inner = self.shared.lock();
            if inner.state != State::Stopped {
                return Err("side-button scrolling is already active".into());
            }
            inner.state = State::Starting;
            inner.error = None;
            inner.stop = Some(stop.clone());
            self.shared.notify(&inner);
        }

        let shared = Arc::clone(&self.shared);
        thread::Builder::new()
            .name("backend".into())
            .spawn(move || {
                {
                    let mut inner = shared.lock();
                    if inner.state == State::Starting {
                        inner.state = State::Running;
                        shared.notify(&inner);
                    }
                }
                let result = run_backend(&settings, &stop);
                let mut inner = shared.lock();
                inner.error = if stop.is_stopped() {
                    None
                } else {
                    result.err()
                };
                inner.state = State::Stopped;
                inner.stop = None;
                shared.notify(&inner);
                shared.stopped.notify_all();
            })
            .map_err(|e| format!("start backend thread: {e}"))?;
        Ok(())
    }

    /// Stops the backend and blocks until it has released the mouse.
    pub fn stop(&self) {
        let mut inner = self.shared.lock();
        if inner.state == State::Stopped {
            return;
        }
        inner.state = State::Stopping;
        self.shared.notify(&inner);
        if let Some(stop) = &inner.stop {
            stop.stop();
        }
        while inner.state != State::Stopped {
            inner = self
                .shared
                .stopped
                .wait(inner)
                .unwrap_or_else(|p| p.into_inner());
        }
    }

    /// Blocks until the backend stops on its own or through `stop`.
    pub fn wait(&self) -> Option<String> {
        let mut inner = self.shared.lock();
        while inner.state != State::Stopped {
            inner = self
                .shared
                .stopped
                .wait(inner)
                .unwrap_or_else(|p| p.into_inner());
        }
        inner.error.clone()
    }
}

/// Picks XInput on X11 when `xinput` is installed, otherwise evdev.
pub fn resolve_backend(backend: Backend) -> Backend {
    match backend {
        Backend::Auto => {
            let x11 = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
            if x11 && xinput::look_path("xinput").is_some() {
                Backend::Xinput
            } else {
                Backend::Evdev
            }
        }
        explicit => explicit,
    }
}

pub fn run_backend(settings: &Settings, stop: &StopSignal) -> Result<(), String> {
    settings.validate()?;
    match resolve_backend(settings.backend) {
        Backend::Xinput => xinput::run(settings, stop),
        _ => evdev::run(settings, stop),
    }
}
