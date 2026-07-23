package main

import (
	"os"
	"strings"
	"testing"
)

func TestSettingsRoundTripAndAutostart(t *testing.T) {
	t.Setenv("XDG_CONFIG_HOME", t.TempDir())

	want := defaultSettings()
	want.Backend = "evdev"
	want.DevicePath = "/dev/input/event7"
	want.Steps = 3
	want.Reverse = true
	want.HoldDelay = "150ms"
	want.RepeatInterval = "40ms"
	if err := saveSettings(want); err != nil {
		t.Fatal(err)
	}

	got, err := loadSettings()
	if err != nil {
		t.Fatal(err)
	}
	if got != want {
		t.Fatalf("loadSettings() = %#v, want %#v", got, want)
	}

	if err := setAutostart(true); err != nil {
		t.Fatal(err)
	}
	enabled, err := autostartEnabled()
	if err != nil {
		t.Fatal(err)
	}
	if !enabled {
		t.Fatal("autostartEnabled() = false after enabling")
	}

	path, err := autostartPath()
	if err != nil {
		t.Fatal(err)
	}
	contents, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(string(contents), "Exec=") || !strings.Contains(string(contents), "--minimized") {
		t.Fatalf("autostart entry is missing its command: %s", contents)
	}

	if err := setAutostart(false); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(path); !os.IsNotExist(err) {
		t.Fatalf("autostart file still exists: %v", err)
	}
}

func TestDesktopArgument(t *testing.T) {
	tests := map[string]struct {
		input string
		want  string
	}{
		"plain": {input: "/usr/local/bin/thumbwheel", want: "/usr/local/bin/thumbwheel"},
		"space": {input: "/home/me/My Apps/thumbwheel", want: "\"/home/me/My Apps/thumbwheel\""},
		"quote": {input: "thumb\"wheel", want: "\"thumb\\\"wheel\""},
		"empty": {input: "", want: "\"\""},
	}
	for name, test := range tests {
		t.Run(name, func(t *testing.T) {
			if got := desktopArgument(test.input); got != test.want {
				t.Fatalf("desktopArgument(%q) = %q, want %q", test.input, got, test.want)
			}
		})
	}
}
