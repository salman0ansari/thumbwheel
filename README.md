# thumbwheel

`thumbwheel` turns a mouse's two side buttons into system-wide scrolling on Linux
and Windows.
It automatically uses XInput on X11 and falls back to evdev/uinput on Wayland.

- Back (`BTN_SIDE` or `BTN_BACK`) scrolls up.
- Forward (`BTN_EXTRA` or `BTN_FORWARD`) scrolls down.
- Holding either button keeps scrolling until it is released.
- Other movement, clicks, and wheel events continue normally.
- The original Back/Forward button events are blocked while it runs.

## Build

Install Go, then run this inside the project folder:

```sh
go build -o thumbwheel .
```

## Run on X11

Run it as your normal desktop user—do **not** use `sudo`:

```sh
./thumbwheel
```

The X11 backend captures physical buttons 8 and 9, blocks their normal
Back/Forward action, and emits labeled XTEST wheel events. This works with
applications that ignore a simple button-map change. It requires `xinput`,
`xdotool`, and GNU `stdbuf`, and restores the original map when you press
`Ctrl+C`. If more than one suitable mouse is attached, select the ID shown by
`xinput list`:

```sh
./thumbwheel -xid 10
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
sudo ./thumbwheel -backend evdev
```

If exactly one physical mouse is present, it is selected automatically. With
multiple mice, the program lists them and asks you to select one:

```sh
sudo ./thumbwheel -backend evdev -device /dev/input/by-id/your-mouse-event-mouse
```

Keep the terminal open and press `Ctrl+C` to stop. You can change the scroll
speed or swap directions:

```sh
sudo ./thumbwheel -backend evdev -steps 3
./thumbwheel -steps 3
./thumbwheel -reverse
./thumbwheel -hold-delay 250ms -repeat-interval 50ms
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
