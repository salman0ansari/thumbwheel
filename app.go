package main

import (
	_ "embed"
	"fmt"
	"strconv"
	"strings"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/app"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/dialog"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/widget"
)

//go:embed assets/thumbwheel-icon.png
var thumbwheelIcon []byte

func settingsFromControls(
	backend *widget.Select,
	xid *widget.Entry,
	device *widget.Entry,
	steps *widget.Entry,
	reverse *widget.Check,
	holdDelay *widget.Entry,
	repeatInterval *widget.Entry,
) (settings, error) {
	parsedSteps, err := strconv.Atoi(strings.TrimSpace(steps.Text))
	if err != nil {
		return settings{}, fmt.Errorf("steps must be a whole number")
	}
	result := settings{
		Backend:        backend.Selected,
		XInputDeviceID: strings.TrimSpace(xid.Text),
		DevicePath:     strings.TrimSpace(device.Text),
		Steps:          parsedSteps,
		Reverse:        reverse.Checked,
		HoldDelay:      strings.TrimSpace(holdDelay.Text),
		RepeatInterval: strings.TrimSpace(repeatInterval.Text),
	}
	if err := result.validate(); err != nil {
		return settings{}, err
	}
	return result, nil
}

func statusText(status backendStatus) string {
	switch status.State {
	case backendStarting:
		return "Starting side-button scrolling…"
	case backendRunning:
		return "● On — side-button scrolling is active"
	case backendStopping:
		return "Stopping side-button scrolling…"
	case backendStopped:
		if status.Err != nil {
			return "● Off — " + status.Err.Error()
		}
		return "● Off — side-button scrolling is disabled"
	default:
		return "Unknown status"
	}
}

func runDesktop(initialSettings settings, minimized bool) error {
	application := app.NewWithID("io.thumbwheel.app")
	icon := fyne.NewStaticResource("thumbwheel-icon.png", thumbwheelIcon)
	application.SetIcon(icon)

	window := application.NewWindow("Thumbwheel")
	window.SetIcon(icon)
	window.Resize(fyne.NewSize(500, 460))
	window.SetCloseIntercept(window.Hide)

	controller := newBackendController()
	currentSettings := initialSettings

	status := widget.NewLabel("")
	status.Wrapping = fyne.TextWrapWord
	backend := widget.NewSelect([]string{"auto", "xinput", "evdev"}, nil)
	backend.SetSelected(currentSettings.Backend)
	xid := widget.NewEntry()
	xid.SetText(currentSettings.XInputDeviceID)
	xid.SetPlaceHolder("Auto-detect when empty")
	device := widget.NewEntry()
	device.SetText(currentSettings.DevicePath)
	device.SetPlaceHolder("Auto-detect when empty")
	steps := widget.NewEntry()
	steps.SetText(strconv.Itoa(currentSettings.Steps))
	reverse := widget.NewCheck("Swap up and down directions", nil)
	reverse.SetChecked(currentSettings.Reverse)
	holdDelay := widget.NewEntry()
	holdDelay.SetText(currentSettings.HoldDelay)
	repeatInterval := widget.NewEntry()
	repeatInterval.SetText(currentSettings.RepeatInterval)
	autostart := widget.NewCheck("Start automatically when I log in", nil)
	if enabled, err := autostartEnabled(); err == nil {
		autostart.SetChecked(enabled)
	}

	toggle := widget.NewButton("Turn on", nil)
	updateStatus := func(next backendStatus) {
		status.SetText(statusText(next))
		switch next.State {
		case backendRunning:
			toggle.SetText("Turn off")
			toggle.Enable()
		case backendStarting, backendStopping:
			toggle.Disable()
		default:
			toggle.SetText("Turn on")
			toggle.Enable()
		}
	}

	start := func(settings settings) {
		if err := controller.Start(settings); err != nil {
			fyne.Do(func() { dialog.ShowError(err, window) })
		}
	}
	stop := func() {
		controller.Stop()
	}
	toggle.OnTapped = func() {
		settings := currentSettings
		go func() {
			if controller.Status().State == backendRunning {
				stop()
				return
			}
			start(settings)
		}()
	}

	form := widget.NewForm(
		widget.NewFormItem("Backend", backend),
		widget.NewFormItem("XInput device ID", xid),
		widget.NewFormItem("evdev device", device),
		widget.NewFormItem("Scroll steps", steps),
		widget.NewFormItem("Hold delay", holdDelay),
		widget.NewFormItem("Repeat interval", repeatInterval),
	)
	form.SubmitText = "Save & restart"
	form.OnSubmit = func() {
		candidate, err := settingsFromControls(backend, xid, device, steps, reverse, holdDelay, repeatInterval)
		if err != nil {
			dialog.ShowError(err, window)
			return
		}
		if err := saveSettings(candidate); err != nil {
			dialog.ShowError(err, window)
			return
		}
		if err := setAutostart(autostart.Checked); err != nil {
			dialog.ShowError(err, window)
			return
		}
		currentSettings = candidate
		go func(settings settings) {
			wasActive := controller.Status().State != backendStopped
			if wasActive {
				stop()
			}
			start(settings)
		}(candidate)
	}

	quit := func() {
		go func() {
			stop()
			application.Quit()
		}()
	}
	window.SetContent(container.NewBorder(
		container.NewVBox(
			widget.NewLabelWithStyle("Thumbwheel", fyne.TextAlignLeading, fyne.TextStyle{Bold: true}),
			status,
		),
		container.NewVBox(toggle, reverse, autostart),
		nil,
		nil,
		form,
	))

	if desktopApplication, ok := application.(desktop.App); ok {
		desktopApplication.SetSystemTrayIcon(icon)
		desktopApplication.SetSystemTrayMenu(fyne.NewMenu("Thumbwheel",
			fyne.NewMenuItem("Show settings", func() {
				window.Show()
				window.RequestFocus()
			}),
			fyne.NewMenuItem("Turn on", func() { go start(currentSettings) }),
			fyne.NewMenuItem("Turn off", func() { go stop() }),
			fyne.NewMenuItemSeparator(),
			fyne.NewMenuItem("Quit", quit),
		))
		desktopApplication.SetSystemTrayWindow(window)
	}

	updateStatus(controller.Status())
	go func() {
		for next := range controller.Updates() {
			status := next
			fyne.Do(func() { updateStatus(status) })
		}
	}()
	go start(currentSettings)
	if !minimized {
		window.Show()
	}
	application.Run()
	stop()
	return nil
}
