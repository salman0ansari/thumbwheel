//! A cancellation signal that blocking code can also wait on with `poll(2)`.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone)]
pub struct StopSignal {
    inner: Arc<Inner>,
}

struct Inner {
    stopped: AtomicBool,
    eventfd: OwnedFd,
}

impl StopSignal {
    pub fn new() -> io::Result<Self> {
        // SAFETY: eventfd has no pointer arguments; the result is checked.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is a freshly created descriptor that nothing else owns.
        let eventfd = unsafe { OwnedFd::from_raw_fd(fd) };
        Ok(StopSignal {
            inner: Arc::new(Inner {
                stopped: AtomicBool::new(false),
                eventfd,
            }),
        })
    }

    pub fn stop(&self) {
        if self.inner.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        let one: u64 = 1;
        // SAFETY: writes 8 bytes from a valid u64 to an eventfd we own.
        unsafe {
            libc::write(
                self.inner.eventfd.as_raw_fd(),
                (&one as *const u64).cast(),
                8,
            );
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.inner.stopped.load(Ordering::SeqCst)
    }

    /// Becomes readable once `stop` is called. Never read from it.
    pub fn fd(&self) -> RawFd {
        self.inner.eventfd.as_raw_fd()
    }

    /// Blocks until `stop` is called.
    pub fn wait(&self) {
        while !self.is_stopped() {
            let mut pollfd = libc::pollfd {
                fd: self.fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd.
            unsafe { libc::poll(&mut pollfd, 1, -1) };
        }
    }
}

/// Blocks until any of the signals is stopped.
pub fn wait_any(signals: &[&StopSignal]) {
    while !signals.iter().any(|s| s.is_stopped()) {
        let mut pollfds: Vec<libc::pollfd> = signals
            .iter()
            .map(|s| libc::pollfd {
                fd: s.fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        // SAFETY: `pollfds` is a valid array of the given length.
        unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, -1) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn wait_returns_after_stop() {
        let signal = StopSignal::new().unwrap();
        let waiter = signal.clone();
        let started = Instant::now();
        let thread = std::thread::spawn(move || waiter.wait());
        std::thread::sleep(Duration::from_millis(20));
        signal.stop();
        signal.stop();
        thread.join().unwrap();
        assert!(signal.is_stopped());
        assert!(started.elapsed() < Duration::from_secs(1));
    }
}
