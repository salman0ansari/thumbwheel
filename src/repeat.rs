//! Press-and-hold scrolling.
//!
//! A press emits one scroll step at once. Holding the button repeats it after
//! `hold_delay`, then every `repeat_interval`, until that button is released.
//! A new direction replaces the held one, so pressing both side buttons is
//! deterministic.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

struct Command {
    direction: i32,
    pressed: bool,
}

pub struct ScrollRepeater {
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
}

impl ScrollRepeater {
    /// Starts the repeater thread. `emit` performs one scroll step. If it
    /// fails, the repeater stops and passes the error to `on_error` once.
    pub fn new(
        hold_delay: Duration,
        repeat_interval: Duration,
        mut emit: impl FnMut(i32) -> Result<(), String> + Send + 'static,
        on_error: impl FnOnce(String) + Send + 'static,
    ) -> Self {
        let (commands, receiver) = mpsc::channel::<Command>();
        let thread = thread::Builder::new()
            .name("scroll-repeater".into())
            .spawn(move || {
                let mut active = 0;
                let mut deadline: Option<Instant> = None;
                let failure = loop {
                    let next = match deadline {
                        Some(at) => {
                            receiver.recv_timeout(at.saturating_duration_since(Instant::now()))
                        }
                        None => receiver.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    };
                    match next {
                        Ok(Command {
                            direction,
                            pressed: true,
                        }) => {
                            if active == direction {
                                continue;
                            }
                            active = direction;
                            if let Err(error) = emit(active) {
                                break Some(error);
                            }
                            deadline = Some(Instant::now() + hold_delay);
                        }
                        Ok(Command {
                            direction,
                            pressed: false,
                        }) => {
                            if active == direction {
                                active = 0;
                                deadline = None;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if active == 0 {
                                deadline = None;
                                continue;
                            }
                            if let Err(error) = emit(active) {
                                break Some(error);
                            }
                            deadline = Some(Instant::now() + repeat_interval);
                        }
                        Err(RecvTimeoutError::Disconnected) => break None,
                    }
                };
                if let Some(error) = failure {
                    on_error(error);
                }
            })
            .expect("spawn scroll repeater thread");
        ScrollRepeater {
            commands: Some(commands),
            thread: Some(thread),
        }
    }

    /// Reports a press or release. Returns false once the repeater has stopped.
    pub fn set(&self, direction: i32, pressed: bool) -> bool {
        self.commands
            .as_ref()
            .is_some_and(|commands| commands.send(Command { direction, pressed }).is_ok())
    }
}

impl Drop for ScrollRepeater {
    fn drop(&mut self) {
        // Closing the channel ends the thread's loop.
        self.commands.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    fn recv(events: &Receiver<i32>, timeout_ms: u64) -> i32 {
        events
            .recv_timeout(Duration::from_millis(timeout_ms))
            .expect("timed out waiting for a scroll event")
    }

    fn repeater(hold_ms: u64, every_ms: u64) -> (ScrollRepeater, Receiver<i32>) {
        let (tx, rx) = mpsc::channel();
        let repeater = ScrollRepeater::new(
            Duration::from_millis(hold_ms),
            Duration::from_millis(every_ms),
            move |direction| {
                tx.send(direction).unwrap();
                Ok(())
            },
            |_| {},
        );
        (repeater, rx)
    }

    #[test]
    fn click_emits_once() {
        let (repeater, events) = repeater(60, 10);
        repeater.set(1, true);
        assert_eq!(recv(&events, 100), 1);
        repeater.set(1, false);
        assert!(
            events.recv_timeout(Duration::from_millis(90)).is_err(),
            "single click repeated"
        );
    }

    #[test]
    fn repeats_while_held() {
        let (repeater, events) = repeater(20, 10);
        repeater.set(-1, true);
        for _ in 0..3 {
            assert_eq!(recv(&events, 100), -1);
        }
        repeater.set(-1, false);
    }

    #[test]
    fn new_direction_replaces_held_one() {
        let (repeater, events) = repeater(1000, 1000);
        repeater.set(1, true);
        assert_eq!(recv(&events, 100), 1);
        repeater.set(-1, true);
        assert_eq!(recv(&events, 100), -1);
        // Releasing the old direction must not stop the new one.
        repeater.set(1, false);
        repeater.set(-1, true);
        assert!(events.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn reports_emitter_errors() {
        let (errors_tx, errors) = mpsc::channel();
        let repeater = ScrollRepeater::new(
            Duration::from_secs(1),
            Duration::from_secs(1),
            |_| Err("emit failed".into()),
            move |error| errors_tx.send(error).unwrap(),
        );
        repeater.set(1, true);
        let error = errors
            .recv_timeout(Duration::from_millis(100))
            .expect("no error reported");
        assert_eq!(error, "emit failed");
    }
}
