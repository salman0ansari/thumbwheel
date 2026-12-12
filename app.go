package main

import (
	_ "embed"
	"fmt"
	"image/color"
	"strconv"
	"strings"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/app"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/dialog"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
	"fyne.io/systray"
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
		return "Starting…"
	case backendRunning:
		return "Enabled"
	case backendStopping:
		return "Stopping…"
	case backendStopped:
		if status.Err != nil {
			return status.Err.Error()
		}
		return "Disabled"
	default:
		return "Unknown status"
	}
}

func statusColor(status backendStatus) color.Color {
	switch status.State {
	case backendRunning:
		return color.NRGBA{R: 38, G: 188, B: 112, A: 255}
	case backendStarting, backendStopping:
		return color.NRGBA{R: 235, G: 165, B: 46, A: 255}
	case backendStopped:
		if status.Err != nil {
			return color.NRGBA{R: 218, G: 77, B: 91, A: 255}
		}
		return color.NRGBA{R: 125, G: 132, B: 145, A: 255}
	default:
		return color.NRGBA{R: 125, G: 132, B: 145, A: 255}
	}
}

func runDesktop(initialSettings settings, minimized bool) error {
	// Every widget update initiated by our backend goroutines is queued through
	// fyne.Do below. Declare that migration explicitly so Fyne uses its modern
	// threading model instead of its legacy compatibility checker.
	app.SetMetadata(fyne.AppMetadata{
		ID:         "io.thumbwheel.app",
		Name:       "Thumbwheel",
		Migrations: map[string]bool{"fyneDo": true},
	})
	application := app.NewWithID("io.thumbwheel.app")
	icon := fyne.NewStaticResource("thumbwheel-icon.png", thumbwheelIcon)
	application.SetIcon(icon)

	window := application.NewWindow("Thumbwheel")
	window.SetIcon(icon)
	window.Resize(fyne.NewSize(560, 680))
	windowVisible := false
	showWindow := func() {
		window.Show()
		window.RequestFocus()
		windowVisible = true
	}
	hideWindow := func() {
		window.Hide()
		windowVisible = false
	}
	window.SetCloseIntercept(hideWindow)

	controller := newBackendController()
	currentSettings := initialSettings

	status := widget.NewLabel("")
	status.Wrapping = fyne.TextWrapWord
	statusLight := canvas.NewCircle(statusColor(backendStatus{State: backendStopped}))
	statusIndicator := container.NewGridWrap(fyne.NewSize(12, 12), statusLight)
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

	toggle := widget.NewButtonWithIcon("Turn on", theme.MediaPlayIcon(), nil)
	toggle.Importance = widget.SuccessImportance
	updateStatus := func(next backendStatus) {
		status.SetText(statusText(next))
		statusLight.FillColor = statusColor(next)
		statusLight.Refresh()
		switch next.State {
		case backendRunning:
			status.Importance = widget.SuccessImportance
			toggle.SetText("Turn off")
			toggle.SetIcon(theme.MediaPauseIcon())
			toggle.Importance = widget.MediumImportance
			toggle.Enable()
		case backendStarting, backendStopping:
			status.Importance = widget.WarningImportance
			toggle.SetIcon(theme.MediaPauseIcon())
			toggle.Importance = widget.MediumImportance
			toggle.Disable()
		default:
			if next.Err != nil {
				status.Importance = widget.DangerImportance
			} else {
				status.Importance = widget.MediumImportance
			}
			toggle.SetText("Turn on")
			toggle.SetIcon(theme.MediaPlayIcon())
			toggle.Importance = widget.SuccessImportance
			toggle.Enable()
		}
		status.Refresh()
		toggle.Refresh()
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

	applySettings := func() {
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
	save := widget.NewButtonWithIcon("Save & restart", theme.ConfirmIcon(), applySettings)
	save.Importance = widget.HighImportance

	quit := func() {
		go func() {
			stop()
			application.Quit()
		}()
	}
	headerIcon := canvas.NewImageFromResource(icon)
	headerIcon.SetMinSize(fyne.NewSize(58, 58))
	headerIcon.FillMode = canvas.ImageFillContain
	headerTitle := canvas.NewText("Thumbwheel", theme.ForegroundColor())
	headerTitle.TextSize = 28
	headerTitle.TextStyle = fyne.TextStyle{Bold: true}
	headerTitle.Alignment = fyne.TextAlignLeading
	headerSubtitle := widget.NewLabel("Make your mouse side buttons scroll.")
	headerText := container.NewVBox(headerTitle, headerSubtitle)
	header := container.NewHBox(headerIcon, headerText)

	statusRow := container.NewBorder(nil, nil, container.NewCenter(statusIndicator), nil, status)
	activityCard := widget.NewCard(
		"Side-button scrolling",
		"",
		container.NewVBox(
			statusRow,
			toggle,
		),
	)
	backendCard := widget.NewCard(
		"Connection",
		"Choose how Thumbwheel listens to your mouse.",
		widget.NewForm(widget.NewFormItem("Backend", backend)),
	)
	behaviorCard := widget.NewCard(
		"Scroll behavior",
		"Tune each press and held-button repeat.",
		container.NewVBox(
			reverse,
			widget.NewForm(
				widget.NewFormItem("Scroll steps", steps),
				widget.NewFormItem("Hold delay", holdDelay),
				widget.NewFormItem("Repeat interval", repeatInterval),
			),
		),
	)
	devicePicker := widget.NewForm(
		widget.NewFormItem("XInput device ID", xid),
		widget.NewFormItem("evdev device", device),
	)
	advanced := widget.NewAccordion(widget.NewAccordionItem("Advanced device selection", devicePicker))
	startupCard := widget.NewCard(
		"Startup",
		"Launch Thumbwheel minimized when you log in.",
		autostart,
	)
	content := container.NewVBox(
		header,
		activityCard,
		backendCard,
		behaviorCard,
		advanced,
		startupCard,
		save,
	)
	window.SetContent(container.NewPadded(container.NewVScroll(content)))

	if desktopApplication, ok := application.(desktop.App); ok {
		desktopApplication.SetSystemTrayIcon(icon)
		desktopApplication.SetSystemTrayMenu(fyne.NewMenu("Thumbwheel",
			fyne.NewMenuItem("Show settings", func() {
				showWindow()
			}),
			fyne.NewMenuItem("Turn on", func() { go start(currentSettings) }),
			fyne.NewMenuItem("Turn off", func() { go stop() }),
			fyne.NewMenuItemSeparator(),
			fyne.NewMenuItem("Quit", quit),
		))
		desktopApplication.SetSystemTrayWindow(window)
		// Fyne shows regular decorated windows on tray click by default. Override
		// that handler so repeated primary clicks show and hide this settings window.
		systray.SetOnTapped(func() {
			fyne.Do(func() {
				if windowVisible {
					hideWindow()
					return
				}
				showWindow()
			})
		})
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
		showWindow()
	}
	application.Run()
	stop()
	return nil
}
