//go:build linux

package main

import (
	"bufio"
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

var pointerIDPattern = regexp.MustCompile(`id=(\d+)\s+\[slave\s+pointer`)

var (
	rawDevicePattern = regexp.MustCompile(`^\s*device:\s+\d+\s+\((\d+)\)`)
	rawDetailPattern = regexp.MustCompile(`^\s*detail:\s+(\d+)`)
)

type rawButtonEvent struct {
	deviceID string
	button   int
	pressed  bool
}

type rawButtonParser struct {
	inButton bool
	pressed  bool
	device   string
}

func (parser *rawButtonParser) consume(line string) (rawButtonEvent, bool) {
	if strings.HasPrefix(line, "EVENT type ") {
		parser.inButton = strings.Contains(line, "(RawButtonPress)") || strings.Contains(line, "(RawButtonRelease)")
		parser.pressed = strings.Contains(line, "(RawButtonPress)")
		parser.device = ""
		return rawButtonEvent{}, false
	}
	if !parser.inButton {
		return rawButtonEvent{}, false
	}
	if match := rawDevicePattern.FindStringSubmatch(line); match != nil {
		parser.device = match[1]
		return rawButtonEvent{}, false
	}
	match := rawDetailPattern.FindStringSubmatch(line)
	if match == nil || parser.device == "" {
		return rawButtonEvent{}, false
	}
	button, err := strconv.Atoi(match[1])
	if err != nil {
		return rawButtonEvent{}, false
	}
	return rawButtonEvent{deviceID: parser.device, button: button, pressed: parser.pressed}, true
}

func getButtonMap(id string) ([]string, error) {
	output, err := exec.Command("xinput", "get-button-map", id).CombinedOutput()
	if err != nil {
		return nil, fmt.Errorf("read XInput button map for device %s: %s", id, strings.TrimSpace(string(output)))
	}
	return strings.Fields(string(output)), nil
}

func setButtonMap(id string, mapping []string) error {
	args := append([]string{"set-button-map", id}, mapping...)
	output, err := exec.Command("xinput", args...).CombinedOutput()
	if err != nil {
		return fmt.Errorf("set XInput button map for device %s: %s", id, strings.TrimSpace(string(output)))
	}
	return nil
}

func chooseXInputMouse(requestedID string) (string, []string, error) {
	if requestedID != "" {
		mapping, err := getButtonMap(requestedID)
		if err != nil {
			return "", nil, err
		}
		if len(mapping) < 9 {
			return "", nil, fmt.Errorf("XInput device %s has only %d buttons; expected at least 9", requestedID, len(mapping))
		}
		return requestedID, mapping, nil
	}

	output, err := exec.Command("xinput", "list", "--short").CombinedOutput()
	if err != nil {
		return "", nil, fmt.Errorf("list XInput devices: %s", strings.TrimSpace(string(output)))
	}

	type candidate struct {
		id      string
		mapping []string
	}
	var candidates []candidate
	for _, line := range strings.Split(string(output), "\n") {
		// XTEST is X11's synthetic test pointer, not a physical mouse.
		if strings.Contains(line, "XTEST") {
			continue
		}
		match := pointerIDPattern.FindStringSubmatch(line)
		if match == nil {
			continue
		}
		mapping, mapErr := getButtonMap(match[1])
		if mapErr == nil && len(mapping) >= 9 {
			candidates = append(candidates, candidate{id: match[1], mapping: mapping})
		}
	}

	switch len(candidates) {
	case 0:
		return "", nil, fmt.Errorf("no XInput pointer with side buttons was found")
	case 1:
		return candidates[0].id, candidates[0].mapping, nil
	default:
		ids := make([]string, len(candidates))
		for i, candidate := range candidates {
			ids[i] = candidate.id
		}
		return "", nil, fmt.Errorf("multiple XInput mice have side buttons (IDs %s); choose one with -xid", strings.Join(ids, ", "))
	}
}

func emitXInputWheel(xdotoolPath string, button, steps int) error {
	output, err := exec.Command(
		xdotoolPath,
		"click",
		"--repeat", strconv.Itoa(steps),
		"--delay", "0",
		strconv.Itoa(button),
	).CombinedOutput()
	if err != nil {
		return fmt.Errorf("emit X11 wheel event: %s", strings.TrimSpace(string(output)))
	}
	return nil
}

func runXInput(
	requestedID string,
	steps int,
	reverse bool,
	holdDelay time.Duration,
	repeatInterval time.Duration,
) error {
	id, original, err := chooseXInputMouse(requestedID)
	if err != nil {
		return err
	}

	xinputPath, err := exec.LookPath("xinput")
	if err != nil {
		return fmt.Errorf("XInput backend requires xinput: %w", err)
	}
	xdotoolPath, err := exec.LookPath("xdotool")
	if err != nil {
		return fmt.Errorf("XInput backend requires xdotool (or use -backend evdev): %w", err)
	}
	stdbufPath, err := exec.LookPath("stdbuf")
	if err != nil {
		return fmt.Errorf("XInput backend requires stdbuf (or use -backend evdev): %w", err)
	}

	// Raw XI2 events retain the physical button number even when the normal
	// mapping is disabled. Listen first so there is no window where a side
	// button can trigger browser Back/Forward after startup.
	command := exec.Command(stdbufPath, "-oL", xinputPath, "test-xi2", "--root")
	stdout, err := command.StdoutPipe()
	if err != nil {
		return fmt.Errorf("capture XInput events: %w", err)
	}
	command.Stderr = os.Stderr
	if err := command.Start(); err != nil {
		return fmt.Errorf("start XInput event capture: %w", err)
	}
	var stopCaptureOnce sync.Once
	stopCapture := func() {
		stopCaptureOnce.Do(func() {
			if command.Process != nil {
				_ = command.Process.Kill()
			}
			_ = command.Wait()
		})
	}

	mapping := append([]string(nil), original...)
	// Suppress the regular button events. They are replaced below with XTEST
	// wheel events whose buttons carry the correct Wheel Up/Down labels.
	mapping[7], mapping[8] = "0", "0"
	if err := setButtonMap(id, mapping); err != nil {
		stopCapture()
		return err
	}
	defer func() {
		stopCapture()
		if restoreErr := setButtonMap(id, original); restoreErr != nil {
			fmt.Fprintln(os.Stderr, "warning: could not restore original mapping:", restoreErr)
		}
	}()

	repeater := newScrollRepeater(holdDelay, repeatInterval, func(direction int) error {
		wheelButton := 4
		if direction < 0 {
			wheelButton = 5
		}
		return emitXInputWheel(xdotoolPath, wheelButton, steps)
	})
	defer repeater.close()

	fmt.Printf("Using XInput device %s (no root access needed)\n", id)
	fmt.Printf("Side-button scrolling is active (%d wheel step(s) per click): Back = up, Forward = down\n", steps)
	fmt.Printf("Hold-to-scroll starts after %s and repeats every %s.\n", holdDelay, repeatInterval)
	fmt.Println("Press Ctrl+C to stop and restore the original button mapping.")

	events := make(chan rawButtonEvent)
	scanDone := make(chan error, 1)
	go func() {
		scanner := bufio.NewScanner(stdout)
		var parser rawButtonParser
		for scanner.Scan() {
			if event, ok := parser.consume(scanner.Text()); ok {
				events <- event
			}
		}
		scanDone <- scanner.Err()
	}()

	interrupt := make(chan os.Signal, 1)
	// Terminal emulators commonly send SIGHUP when their window is closed.
	// Handling it here ensures the original Back/Forward mapping is restored.
	signal.Notify(interrupt, os.Interrupt, syscall.SIGTERM, syscall.SIGHUP)
	defer signal.Stop(interrupt)

	for {
		select {
		case <-interrupt:
			return nil
		case scanErr := <-scanDone:
			stopCapture()
			if scanErr != nil {
				return fmt.Errorf("read XInput events: %w", scanErr)
			}
			return fmt.Errorf("capture XInput events: event listener stopped unexpectedly")
		case repeatErr := <-repeater.errors:
			return repeatErr
		case event := <-events:
			if event.deviceID != id || (event.button != 8 && event.button != 9) {
				continue
			}
			direction := 1
			if event.button == 9 {
				direction = -1
			}
			if reverse {
				direction = -direction
			}
			repeater.set(direction, event.pressed)
		}
	}
}
