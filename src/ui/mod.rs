//! The desktop interface: a settings window and a tray icon.

mod components;
mod theme;
mod view;

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Global, Image, ImageFormat, MenuItem, QuitMode, TitlebarOptions,
    WindowBounds, WindowHandle, WindowOptions, actions, px, size,
};
use gpui_tray::{Icon, Tray};

use crate::controller::{Controller, State, Status};
use crate::settings::Settings;
use view::SettingsView;

const ICON_PNG: &[u8] = include_bytes!("../../assets/thumbwheel-icon.png");
const APP_ID: &str = "io.thumbwheel.app";

actions!(
    thumbwheel,
    [ToggleWindow, OpenSettings, ToggleScrolling, Quit]
);

/// Application-wide state shared by the window and the tray.
pub struct AppState {
    pub controller: Controller,
    /// The settings the backend is running with, as last saved.
    pub settings: Settings,
    pub status: Status,
    pub icon: Arc<Image>,
    window_icon: Arc<image::RgbaImage>,
    window: Option<WindowHandle<SettingsView>>,
    tray: Option<Tray>,
}

impl Global for AppState {}

pub fn run(settings: Settings, minimized: bool) -> Result<(), String> {
    let decoded = image::load_from_memory_with_format(ICON_PNG, image::ImageFormat::Png)
        .map_err(|e| format!("decode icon: {e}"))?;
    let window_icon = Arc::new(
        decoded
            .resize(128, 128, image::imageops::FilterType::Triangle)
            .to_rgba8(),
    );
    let tray_rgba = decoded
        .resize_exact(64, 64, image::imageops::FilterType::Triangle)
        .to_rgba8();

    gpui_platform::application()
        // The tray keeps the app alive after its window closes.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let (status_tx, status_rx) = async_channel::unbounded::<Status>();
            let controller = Controller::new(move |status| {
                let _ = status_tx.try_send(status);
            });
            cx.set_global(AppState {
                status: controller.status(),
                controller,
                settings,
                icon: Arc::new(Image::from_bytes(ImageFormat::Png, ICON_PNG.to_vec())),
                window_icon,
                window: None,
                tray: None,
            });

            cx.on_action(|_: &ToggleWindow, cx| toggle_window(cx))
                .on_action(|_: &OpenSettings, cx| open_window(cx))
                .on_action(|_: &ToggleScrolling, cx| toggle_scrolling(cx))
                .on_action(|_: &Quit, cx| quit(cx));

            cx.on_window_closed(|cx, closed| {
                let state = cx.global_mut::<AppState>();
                if state.window.is_some_and(|w| w.window_id() == closed) {
                    state.window = None;
                }
            })
            .detach();

            cx.spawn(async move |cx| {
                while let Ok(status) = status_rx.recv().await {
                    cx.update(|cx| {
                        cx.global_mut::<AppState>().status = status;
                        refresh_tray(cx);
                    });
                }
            })
            .detach();

            match build_tray(tray_rgba, cx) {
                Ok(tray) => cx.global_mut::<AppState>().tray = Some(tray),
                // No StatusNotifier host (e.g. stock GNOME): the window still works.
                Err(error) => eprintln!("thumbwheel: tray icon unavailable: {error}"),
            }

            let has_tray = cx.global::<AppState>().tray.is_some();
            if !minimized || !has_tray {
                open_window(cx);
            }
            set_scrolling(true, cx);
        });
    Ok(())
}

fn build_tray(rgba: image::RgbaImage, cx: &mut App) -> gpui_tray::Result<Tray> {
    let (width, height) = rgba.dimensions();
    let icon = Icon::from_rgba(rgba.into_raw(), width, height).build()?;
    Tray::builder()
        .icon(icon)
        .title("Thumbwheel")
        .tooltip("Thumbwheel")
        .on_activate(ToggleWindow)
        .menu(|cx| {
            let state = &cx.global::<AppState>().status.state;
            let on = matches!(state, State::Running | State::Starting);
            let busy = matches!(state, State::Starting | State::Stopping);
            vec![
                MenuItem::action("Open Settings", OpenSettings),
                MenuItem::separator(),
                MenuItem::action("Side-Button Scrolling", ToggleScrolling)
                    .checked(on)
                    .disabled(busy),
                MenuItem::separator(),
                MenuItem::action("Quit Thumbwheel", Quit),
            ]
        })
        .build(cx)
}

fn refresh_tray(cx: &mut App) {
    if let Some(tray) = cx.global::<AppState>().tray.clone()
        && let Err(error) = tray.refresh_menu(cx)
    {
        eprintln!("thumbwheel: refresh tray menu: {error}");
    }
}

fn open_window(cx: &mut App) {
    if let Some(handle) = cx.global::<AppState>().window {
        let focused = handle.update(cx, |_, window, _| window.activate());
        if focused.is_ok() {
            return;
        }
    }
    let bounds = Bounds::centered(None, size(px(560.), px(760.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Thumbwheel".into()),
            ..Default::default()
        }),
        app_id: Some(APP_ID.into()),
        window_min_size: Some(size(px(440.), px(480.))),
        icon: Some(cx.global::<AppState>().window_icon.clone()),
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| {
        cx.new(|cx| SettingsView::new(window, cx))
    }) {
        Ok(handle) => {
            cx.global_mut::<AppState>().window = Some(handle);
            cx.activate(true);
        }
        Err(error) => eprintln!("thumbwheel: open settings window: {error}"),
    }
}

fn toggle_window(cx: &mut App) {
    match cx.global::<AppState>().window {
        Some(handle) => {
            let closed = handle.update(cx, |_, window, _| window.remove_window());
            if closed.is_err() {
                cx.global_mut::<AppState>().window = None;
                open_window(cx);
            }
        }
        None => open_window(cx),
    }
}

fn toggle_scrolling(cx: &mut App) {
    match cx.global::<AppState>().status.state {
        State::Stopped => set_scrolling(true, cx),
        State::Running => set_scrolling(false, cx),
        State::Starting | State::Stopping => {}
    }
}

/// Starts or stops the backend off the main thread; stopping blocks until the
/// mouse is released.
pub fn set_scrolling(on: bool, cx: &mut App) {
    let state = cx.global::<AppState>();
    let controller = state.controller.clone();
    let settings = state.settings.clone();
    run_controller(cx, move || {
        if on {
            controller.start(settings)
        } else {
            controller.stop();
            Ok(())
        }
    });
}

/// Stops the backend if it runs, then starts it with `settings`.
pub fn restart(settings: Settings, cx: &mut App) {
    let controller = cx.global::<AppState>().controller.clone();
    run_controller(cx, move || {
        controller.stop();
        controller.start(settings)
    });
}

fn run_controller(cx: &mut App, work: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let task = cx.background_spawn(async move { work() });
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            cx.update(|cx| cx.global_mut::<AppState>().status.error = Some(error));
        }
    })
    .detach();
}

fn quit(cx: &mut App) {
    let controller = cx.global::<AppState>().controller.clone();
    let stopped = cx.background_spawn(async move { controller.stop() });
    cx.spawn(async move |cx| {
        stopped.await;
        cx.update(|cx| {
            if let Some(tray) = cx.global_mut::<AppState>().tray.take() {
                let _ = tray.close(cx);
            }
            cx.quit();
        });
    })
    .detach();
}
