package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"time"
)

const appDirectoryName = "thumbwheel"

type settings struct {
	Backend        string `json:"backend"`
	XInputDeviceID string `json:"xinput_device_id,omitempty"`
	DevicePath     string `json:"device_path,omitempty"`
	Steps          int    `json:"steps"`
	Reverse        bool   `json:"reverse"`
	HoldDelay      string `json:"hold_delay"`
	RepeatInterval string `json:"repeat_interval"`
}

func defaultSettings() settings {
	return settings{
		Backend:        "auto",
		Steps:          1,
		HoldDelay:      "300ms",
		RepeatInterval: "60ms",
	}
}

func (settings settings) durations() (time.Duration, time.Duration, error) {
	holdDelay, err := time.ParseDuration(settings.HoldDelay)
	if err != nil {
		return 0, 0, fmt.Errorf("invalid hold delay: %w", err)
	}
	repeatInterval, err := time.ParseDuration(settings.RepeatInterval)
	if err != nil {
		return 0, 0, fmt.Errorf("invalid repeat interval: %w", err)
	}
	return holdDelay, repeatInterval, nil
}

func (settings settings) validate() error {
	if settings.Backend != "auto" && settings.Backend != "xinput" && settings.Backend != "evdev" {
		return fmt.Errorf("backend must be auto, xinput, or evdev")
	}
	if settings.Steps < 1 || settings.Steps > 100 {
		return fmt.Errorf("steps must be between 1 and 100")
	}
	holdDelay, repeatInterval, err := settings.durations()
	if err != nil {
		return err
	}
	if holdDelay < 0 {
		return fmt.Errorf("hold delay must not be negative")
	}
	if repeatInterval <= 0 {
		return fmt.Errorf("repeat interval must be greater than zero")
	}
	return nil
}

func appConfigDirectory() (string, error) {
	configDirectory, err := os.UserConfigDir()
	if err != nil {
		return "", fmt.Errorf("find configuration directory: %w", err)
	}
	return filepath.Join(configDirectory, appDirectoryName), nil
}

func settingsPath() (string, error) {
	configDirectory, err := appConfigDirectory()
	if err != nil {
		return "", err
	}
	return filepath.Join(configDirectory, "settings.json"), nil
}

func loadSettings() (settings, error) {
	path, err := settingsPath()
	if err != nil {
		return settings{}, err
	}
	contents, err := os.ReadFile(path)
	if os.IsNotExist(err) {
		return defaultSettings(), nil
	}
	if err != nil {
		return settings{}, fmt.Errorf("read settings: %w", err)
	}

	var stored settings
	if err := json.Unmarshal(contents, &stored); err != nil {
		return settings{}, fmt.Errorf("read settings: %w", err)
	}
	if err := stored.validate(); err != nil {
		return settings{}, fmt.Errorf("read settings: %w", err)
	}
	return stored, nil
}

func saveSettings(settings settings) error {
	if err := settings.validate(); err != nil {
		return err
	}
	path, err := settingsPath()
	if err != nil {
		return err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return fmt.Errorf("create configuration directory: %w", err)
	}
	contents, err := json.MarshalIndent(settings, "", "  ")
	if err != nil {
		return fmt.Errorf("encode settings: %w", err)
	}
	if err := os.WriteFile(path, append(contents, '\n'), 0o600); err != nil {
		return fmt.Errorf("save settings: %w", err)
	}
	return nil
}

func autostartPath() (string, error) {
	configDirectory, err := os.UserConfigDir()
	if err != nil {
		return "", fmt.Errorf("find configuration directory: %w", err)
	}
	return filepath.Join(configDirectory, "autostart", "thumbwheel.desktop"), nil
}

func autostartEnabled() (bool, error) {
	path, err := autostartPath()
	if err != nil {
		return false, err
	}
	_, err = os.Stat(path)
	if os.IsNotExist(err) {
		return false, nil
	}
	if err != nil {
		return false, fmt.Errorf("check autostart: %w", err)
	}
	return true, nil
}

func desktopArgument(value string) string {
	if value == "" {
		return "\"\""
	}
	if !strings.ContainsAny(value, " \t\n\\\"'`$&;|<>*?()[]{}") {
		return value
	}
	value = strings.ReplaceAll(value, "\\", "\\\\")
	value = strings.ReplaceAll(value, "\"", "\\\"")
	return "\"" + value + "\""
}

func setAutostart(enabled bool) error {
	path, err := autostartPath()
	if err != nil {
		return err
	}
	if !enabled {
		if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
			return fmt.Errorf("disable autostart: %w", err)
		}
		return nil
	}

	executable, err := os.Executable()
	if err != nil {
		return fmt.Errorf("find executable for autostart: %w", err)
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return fmt.Errorf("create autostart directory: %w", err)
	}
	contents := fmt.Sprintf(`[Desktop Entry]
Type=Application
Name=Thumbwheel
Comment=Turn mouse side buttons into scrolling
Exec=%s --minimized
Terminal=false
`, desktopArgument(executable))
	if err := os.WriteFile(path, []byte(contents), 0o600); err != nil {
		return fmt.Errorf("enable autostart: %w", err)
	}
	return nil
}
