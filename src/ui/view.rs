//! The settings window.

use std::time::Duration;

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, img, prelude::*, px,
};

use super::components::{ButtonStyle, button, choice, row, section, segmented, stepper, switch};
use super::theme::Theme;
use super::{AppState, restart, set_scrolling};
use crate::controller::{State, resolve_backend};
use crate::settings::{self, Backend, Settings};
use crate::{duration, evdev, xinput};

const HOLD_DELAY: StepRange = StepRange {
    min: 0,
    max: 2000,
    step: 25,
};
const REPEAT_INTERVAL: StepRange = StepRange {
    min: 10,
    max: 1000,
    step: 10,
};

/// Millisecond bounds for a duration stepper.
#[derive(Clone, Copy)]
struct StepRange {
    min: u64,
    max: u64,
    step: u64,
}

impl StepRange {
    /// Moves to the next multiple of `step` in `direction`, within bounds.
    fn nudge(self, current: u64, direction: i64) -> u64 {
        let snapped = current / self.step * self.step;
        let next = if direction > 0 {
            snapped + self.step
        } else if snapped < current {
            snapped
        } else {
            snapped.saturating_sub(self.step)
        };
        next.clamp(self.min, self.max)
    }
}

fn millis(text: &str) -> u64 {
    duration::parse(text)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone)]
struct Device {
    value: String,
    label: String,
    detail: String,
}

enum Devices {
    Scanning,
    Found(Vec<Device>),
    Failed(String),
}

enum Notice {
    Saved,
    Error(String),
}

pub struct SettingsView {
    draft: Settings,
    saved: Settings,
    autostart: bool,
    autostart_saved: bool,
    devices: Devices,
    /// The backend the device list was scanned for.
    devices_backend: Backend,
    notice: Option<Notice>,
    _observe_state: Subscription,
}

impl SettingsView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let saved = cx.global::<AppState>().settings.clone();
        let (autostart, notice) = match settings::autostart_enabled() {
            Ok(enabled) => (enabled, None),
            Err(error) => (false, Some(Notice::Error(error))),
        };
        let mut view = SettingsView {
            draft: saved.clone(),
            saved,
            autostart,
            autostart_saved: autostart,
            devices: Devices::Scanning,
            devices_backend: Backend::Auto,
            notice,
            _observe_state: cx.observe_global::<AppState>(|_, cx| cx.notify()),
        };
        view.scan_devices(cx);
        view
    }

    fn is_dirty(&self) -> bool {
        self.draft != self.saved || self.autostart != self.autostart_saved
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        change(&mut self.draft);
        self.notice = None;
        cx.notify();
    }

    fn scan_devices(&mut self, cx: &mut Context<Self>) {
        let backend = resolve_backend(self.draft.backend);
        self.devices = Devices::Scanning;
        self.devices_backend = backend;
        let scan = cx.background_spawn(async move { list_devices(backend) });
        cx.spawn(async move |this, cx| {
            let result = scan.await;
            this.update(cx, |view, cx| {
                // Ignore results for a backend the user has since switched away from.
                if view.devices_backend == backend {
                    view.devices = match result {
                        Ok(found) => Devices::Found(found),
                        Err(error) => Devices::Failed(error),
                    };
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let result =
            settings::save(&self.draft).and_then(|()| settings::set_autostart(self.autostart));
        match result {
            Ok(()) => {
                self.saved = self.draft.clone();
                self.autostart_saved = self.autostart;
                self.notice = Some(Notice::Saved);
                cx.global_mut::<AppState>().settings = self.saved.clone();
                restart(self.saved.clone(), cx);
            }
            Err(error) => self.notice = Some(Notice::Error(error)),
        }
        cx.notify();
    }

    fn revert(&mut self, cx: &mut Context<Self>) {
        let backend_changed = self.draft.backend != self.saved.backend;
        self.draft = self.saved.clone();
        self.autostart = self.autostart_saved;
        self.notice = None;
        if backend_changed {
            self.scan_devices(cx);
        }
        cx.notify();
    }

    fn header(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let state = cx.global::<AppState>();
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(img(state.icon.clone()).size(px(40.)).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child("Thumbwheel"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("Scroll with your mouse's side buttons"),
                    ),
            )
    }

    fn status_card(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let status = cx.global::<AppState>().status.clone();
        let reverse = self.saved.reverse;
        let (label, color, detail): (&str, _, SharedString) = match (status.state, &status.error) {
            (State::Running, _) => (
                "On",
                theme.success,
                if reverse {
                    "Back scrolls down · Forward scrolls up".into()
                } else {
                    "Back scrolls up · Forward scrolls down".into()
                },
            ),
            (State::Starting, _) => (
                "Starting…",
                theme.warning,
                "Taking over the side buttons".into(),
            ),
            (State::Stopping, _) => (
                "Stopping…",
                theme.warning,
                "Giving the side buttons back".into(),
            ),
            (State::Stopped, Some(_)) => {
                ("Stopped", theme.error, "Thumbwheel hit a problem".into())
            }
            (State::Stopped, None) => (
                "Off",
                theme.text_faint,
                "Side buttons act as Back and Forward".into(),
            ),
        };
        let on = matches!(status.state, State::Running | State::Starting);
        let can_toggle = matches!(status.state, State::Running | State::Stopped);

        div()
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .px(px(14.))
                    .py(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().size(px(8.)).rounded_full().bg(color))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text)
                                            .child(format!("Side-button scrolling: {label}")),
                                    ),
                            )
                            .child(div().text_xs().text_color(theme.text_muted).child(detail)),
                    )
                    .child(switch("scrolling", on, can_toggle, theme, move |_, cx| {
                        set_scrolling(!on, cx)
                    })),
            )
            .when_some(status.error, |card, error| {
                card.child(
                    div()
                        .mx(px(10.))
                        .mb(px(10.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(6.))
                        .bg(theme.error_surface)
                        .border_1()
                        .border_color(theme.error)
                        .text_xs()
                        .text_color(theme.text)
                        .child(error),
                )
            })
    }

    fn scrolling_section(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let steps = self.draft.steps;
        let hold = millis(&self.draft.hold_delay);
        let repeat = millis(&self.draft.repeat_interval);
        let this = cx.entity();

        let duration_stepper = |id: &'static str,
                                value: u64,
                                range: StepRange,
                                apply: fn(&mut Settings, String)| {
            let down = this.clone();
            let up = this.clone();
            stepper(
                id,
                format!("{value} ms"),
                value > range.min,
                value < range.max,
                theme,
                move |_, cx| {
                    down.update(cx, |view, cx| {
                        let next = duration::format(Duration::from_millis(range.nudge(value, -1)));
                        view.edit(cx, |s| apply(s, next));
                    })
                },
                move |_, cx| {
                    up.update(cx, |view, cx| {
                        let next = duration::format(Duration::from_millis(range.nudge(value, 1)));
                        view.edit(cx, |s| apply(s, next));
                    })
                },
            )
        };

        let (down, up, rev) = (this.clone(), this.clone(), this.clone());
        section(
            "Scrolling",
            theme,
            vec![
                row(
                    "Scroll steps",
                    Some("Wheel notches per button press".into()),
                    theme,
                    stepper(
                        "steps",
                        steps.to_string(),
                        steps > 1,
                        steps < 100,
                        theme,
                        move |_, cx| down.update(cx, |v, cx| v.edit(cx, |s| s.steps -= 1)),
                        move |_, cx| up.update(cx, |v, cx| v.edit(cx, |s| s.steps += 1)),
                    ),
                ),
                row(
                    "Hold delay",
                    Some("How long to hold before scrolling repeats".into()),
                    theme,
                    duration_stepper("hold", hold, HOLD_DELAY, |s, v| s.hold_delay = v),
                ),
                row(
                    "Repeat interval",
                    Some("Time between steps while held".into()),
                    theme,
                    duration_stepper("repeat", repeat, REPEAT_INTERVAL, |s, v| {
                        s.repeat_interval = v
                    }),
                ),
                row(
                    "Reverse direction",
                    Some("Back scrolls down, Forward scrolls up".into()),
                    theme,
                    switch("reverse", self.draft.reverse, true, theme, move |_, cx| {
                        rev.update(cx, |v, cx| v.edit(cx, |s| s.reverse = !s.reverse))
                    }),
                ),
            ],
        )
    }

    fn device_section(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let backend_this = this.clone();
        let mut rows = vec![row(
            "Input method",
            Some(match self.draft.backend {
                Backend::Auto => format!(
                    "Using {} on this session",
                    resolve_backend(Backend::Auto).label()
                )
                .into(),
                Backend::Xinput => "X11 only; needs xinput and xdotool".into(),
                Backend::Evdev => "Works on Wayland; needs access to /dev/uinput".into(),
            }),
            theme,
            segmented(
                "backend",
                &Backend::ALL.map(|b| (b, b.label())),
                self.draft.backend,
                theme,
                move |backend, _, cx| {
                    backend_this.update(cx, |view, cx| {
                        if view.draft.backend != backend {
                            view.edit(cx, |s| s.backend = backend);
                            if resolve_backend(backend) != view.devices_backend {
                                view.scan_devices(cx);
                            }
                        }
                    })
                },
            ),
        )];

        let rescan_this = this.clone();
        let mouse_header = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(14.))
            .pt(px(10.))
            .pb(px(4.))
            .child(div().text_sm().text_color(theme.text).child("Mouse"))
            .child(button(
                "rescan",
                "Rescan",
                ButtonStyle::Subtle,
                !matches!(self.devices, Devices::Scanning),
                theme,
                move |_, cx| rescan_this.update(cx, |view, cx| view.scan_devices(cx)),
            ));

        let xinput = self.devices_backend == Backend::Xinput;
        let selected = if xinput {
            &self.draft.xinput_device_id
        } else {
            &self.draft.device_path
        };
        let set_device = move |value: String| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut gpui::App| {
                let value = value.clone();
                this.update(cx, |view, cx| {
                    view.edit(cx, |s| {
                        if xinput {
                            s.xinput_device_id = value;
                        } else {
                            s.device_path = value;
                        }
                    })
                })
            }
        };

        let mut list: Vec<AnyElement> = vec![choice(
            "device-auto",
            "Detect automatically",
            Some("Works when exactly one mouse has side buttons".into()),
            selected.is_empty(),
            theme,
            set_device(String::new()),
        )];
        match &self.devices {
            Devices::Scanning => list.push(hint("Looking for mice…", theme)),
            Devices::Failed(error) => list.push(hint(error.clone(), theme)),
            Devices::Found(found) => {
                if found.is_empty() {
                    list.push(hint("No mice with side buttons found", theme));
                }
                for (index, device) in found.iter().enumerate() {
                    list.push(choice(
                        ("device", index),
                        device.label.clone(),
                        Some(device.detail.clone().into()),
                        *selected == device.value,
                        theme,
                        set_device(device.value.clone()),
                    ));
                }
                let missing = !selected.is_empty() && !found.iter().any(|d| d.value == *selected);
                if missing {
                    list.push(choice(
                        "device-saved",
                        selected.clone(),
                        Some("Saved choice · not connected".into()),
                        true,
                        theme,
                        set_device(selected.clone()),
                    ));
                }
            }
        }
        rows.push(
            div()
                .pb(px(6.))
                .child(mouse_header)
                .children(list)
                .into_any_element(),
        );

        section("Device", theme, rows)
    }

    fn startup_section(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        section(
            "Startup",
            theme,
            vec![row(
                "Start at login",
                Some("Launch Thumbwheel minimized to the tray".into()),
                theme,
                switch("autostart", self.autostart, true, theme, move |_, cx| {
                    this.update(cx, |view, cx| {
                        view.autostart = !view.autostart;
                        view.notice = None;
                        cx.notify();
                    })
                }),
            )],
        )
    }

    fn footer(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.is_dirty();
        let (message, color): (SharedString, _) = match (&self.notice, dirty) {
            (Some(Notice::Error(error)), _) => (error.clone().into(), theme.error),
            (_, true) => ("Unsaved changes".into(), theme.warning),
            (Some(Notice::Saved), false) => ("Saved · scrolling restarted".into(), theme.success),
            (None, false) => ("All changes saved".into(), theme.text_faint),
        };
        let (save_this, revert_this) = (cx.entity(), cx.entity());
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(20.))
            .py(px(10.))
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(color)
                    .truncate()
                    .child(message),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button(
                        "revert",
                        "Revert",
                        ButtonStyle::Subtle,
                        dirty,
                        theme,
                        move |_, cx| revert_this.update(cx, |view, cx| view.revert(cx)),
                    ))
                    .child(button(
                        "save",
                        "Save & Restart",
                        ButtonStyle::Primary,
                        dirty,
                        theme,
                        move |_, cx| save_this.update(cx, |view, cx| view.save(cx)),
                    )),
            )
    }
}

fn hint(text: impl Into<SharedString>, theme: &Theme) -> AnyElement {
    div()
        .px(px(14.))
        .py(px(8.))
        .text_xs()
        .text_color(theme.text_faint)
        .child(text.into())
        .into_any_element()
}

fn list_devices(backend: Backend) -> Result<Vec<Device>, String> {
    if backend == Backend::Xinput {
        return Ok(xinput::list_side_button_mice()?
            .into_iter()
            .map(|p| Device {
                detail: format!("XInput ID {}", p.id),
                value: p.id,
                label: p.name,
            })
            .collect());
    }
    Ok(evdev::candidate_devices()
        .into_iter()
        .map(|path| Device {
            label: evdev::device_label(&path),
            detail: path.display().to_string(),
            value: path.display().to_string(),
        })
        .collect())
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_window(window);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.text)
            .child(
                div()
                    .id("content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(20.))
                            .px(px(20.))
                            .pt(px(20.))
                            .pb(px(24.))
                            .child(self.header(&theme, cx))
                            .child(self.status_card(&theme, cx))
                            .child(self.scrolling_section(&theme, cx))
                            .child(self.device_section(&theme, cx))
                            .child(self.startup_section(&theme, cx)),
                    ),
            )
            .child(self.footer(&theme, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudges_snap_to_steps() {
        assert_eq!(HOLD_DELAY.nudge(300, 1), 325);
        assert_eq!(HOLD_DELAY.nudge(300, -1), 275);
        assert_eq!(HOLD_DELAY.nudge(310, -1), 300);
        assert_eq!(HOLD_DELAY.nudge(310, 1), 325);
        assert_eq!(HOLD_DELAY.nudge(0, -1), 0);
        assert_eq!(REPEAT_INTERVAL.nudge(10, -1), 10);
        assert_eq!(REPEAT_INTERVAL.nudge(1000, 1), 1000);
    }
}
