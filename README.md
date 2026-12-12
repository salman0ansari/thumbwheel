<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/header-dark.png">
    <img alt="Thumbwheel" src="assets/brand/header-light.png" width="460">
  </picture>
</p>

<h3 align="center">Scroll with your mouse's side buttons.</h3>

<p align="center">Back scrolls up, Forward scrolls down, everywhere on your Linux desktop.</p>

<p align="center">
  <img alt="Platform: Linux" src="https://img.shields.io/badge/platform-Linux-1f2430?style=flat&labelColor=0d1117">&nbsp;
  <img alt="Display: X11 and Wayland" src="https://img.shields.io/badge/display-X11%20%C2%B7%20Wayland-1f2430?style=flat&labelColor=0d1117">&nbsp;
  <img alt="Written in Rust" src="https://img.shields.io/badge/rust-2024-3b82f6?style=flat&labelColor=0d1117">&nbsp;
  <img alt="UI: GPUI" src="https://img.shields.io/badge/ui-GPUI-3b82f6?style=flat&labelColor=0d1117">
</p>

<p align="center">
  <a href="#build">Build</a> &nbsp;·&nbsp;
  <a href="#desktop-controls">Desktop controls</a> &nbsp;·&nbsp;
  <a href="#run-on-x11">X11</a> &nbsp;·&nbsp;
  <a href="#run-on-wayland">Wayland</a>
</p>

`thumbwheel` turns a mouse's two side buttons into system-wide scrolling on Linux.
It has a small settings window and system-tray menu, automatically uses XInput on
X11, and falls back to evdev/uinput on Wayland.

- Back (`BTN_SIDE` or `BTN_BACK`) scrolls up.
- Forward (`BTN_EXTRA` or `BTN_FORWARD`) scrolls down.
- Holding either button keeps scrolling until it is released.
- Other movement, clicks, and wheel events continue normally.
- The original Back/Forward button events are blocked while it runs.

## Build

Thumbwheel is written in Rust with a [GPUI](https://gpui-ce.github.io/) interface.
Install Rust, a C compiler, and the libraries GPUI needs on Linux (Vulkan
drivers, `libxkbcommon`, `libxcb`, `libwayland`, `fontconfig`, `freetype`), then
run this inside the project folder:

```sh
cargo build --release
cp target/release/thumbwheel .
```

[Forge](https://forge.prismsdk.dev/) works as a drop-in replacement:
`forge build --release`.

Development builds leave out debug info to keep `target/` small; see
`[profile.dev]` in `Cargo.toml`.

## Desktop controls

Run the program normally to open the settings window and add a tray icon:

```sh
./thumbwheel
```

Side-button scrolling starts automatically. Use the switch in the window, or
**Side-Button Scrolling** in the tray menu, to turn it off or on at any time.
Clicking the tray icon shows or hides the window. Stopping restores the XInput button map or
releases the evdev grab before the app reports that it is off.

The window saves your backend, device, scrolling, and repeat settings in
`$XDG_CONFIG_HOME/thumbwheel/settings.json`. Turn on **Start at login** and click
**Save & Restart** to create the standard XDG autostart entry
at `$XDG_CONFIG_HOME/autostart/thumbwheel.desktop`. It launches Thumbwheel
minimized on future logins.

Some desktop environments, notably a stock GNOME installation, need a
StatusNotifier/AppIndicator extension before tray icons are visible. The settings
window still works when no tray is available.

For terminal-only use, including scripts and troubleshooting, pass `--no-tray`:

```sh
./thumbwheel --no-tray
```

## Run on X11

Run it as your normal desktop user—do **not** use `sudo`. The settings window is
the preferred way to select an XInput device, but these terminal commands remain
available with `--no-tray`:

```sh
./thumbwheel --no-tray
```

The X11 backend captures physical buttons 8 and 9, blocks their normal
Back/Forward action, and emits labeled XTEST wheel events. This works with
applications that ignore a simple button-map change. It requires `xinput`,
`xdotool`, and GNU `stdbuf`, and restores the original map when you press
`Ctrl+C`. If more than one suitable mouse is attached, select the ID shown by
`xinput list`:

```sh
./thumbwheel --no-tray -xid 10
```

To restore this mouse manually after an unclean exit:

```sh
xinput set-button-map 10 1 2 3 4 5 6 7 8 9
```

## Run on Wayland

The Wayland-compatible backend uses evdev/uinput. Ensure the `uinput` kernel
module is loaded:

```sh
sudo modprobe uinput
```

For the first test, run it as root:

```sh
sudo ./thumbwheel --no-tray -backend evdev
```

If exactly one physical mouse is present, it is selected automatically. With
multiple mice, the program lists them and asks you to select one:

```sh
sudo ./thumbwheel --no-tray -backend evdev -device /dev/input/by-id/your-mouse-event-mouse
```

Keep the terminal open and press `Ctrl+C` to stop. You can change the scroll
speed or swap directions:

```sh
sudo ./thumbwheel --no-tray -backend evdev -steps 3
./thumbwheel --no-tray -steps 3
./thumbwheel --no-tray -reverse
./thumbwheel --no-tray -hold-delay 250ms -repeat-interval 50ms
```

`-hold-delay` controls how long a button must be held before repeating starts.
`-repeat-interval` controls the speed while it is held.

Running permanently as a normal user is best done with a small udev rule and a
systemd user service. The exact udev match should be based on the mouse's vendor
and product IDs rather than granting broad access to every keyboard and mouse.

## Find the mouse manually

```sh
ls -l /dev/input/by-id/*-event-mouse
```

If that path does not exist, use `sudo evtest` to identify the correct
`/dev/input/eventN` device. Selecting the wrong device can temporarily block its
input until the program is stopped.

## Artwork

The pixel-art icon and README headers are drawn by
[`assets/brand/generate.py`](assets/brand/generate.py), using only the Python
standard library. Edit the `ICON` grid or the font there and run
`python3 assets/brand/generate.py` to redraw every image, including the app
icon at `assets/thumbwheel-icon.png`.
