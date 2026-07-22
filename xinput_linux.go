//go:build linux

package main

import (
	"fmt"
	"os"
	"os/exec"
	"os/signal"
	"regexp"
	"strings"
	"syscall"
)

var pointerIDPattern = regexp.MustCompile(`id=(\d+)\s+\[slave\s+pointer`)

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

func runXInput(requestedID string, reverse bool) error {
	id, original, err := chooseXInputMouse(requestedID)
	if err != nil {
		return err
	}

	mapping := append([]string(nil), original...)
	mapping[7], mapping[8] = "4", "5"
	if reverse {
		mapping[7], mapping[8] = mapping[8], mapping[7]
	}
	if err := setButtonMap(id, mapping); err != nil {
		return err
	}
	defer func() {
		if restoreErr := setButtonMap(id, original); restoreErr != nil {
			fmt.Fprintln(os.Stderr, "warning: could not restore original mapping:", restoreErr)
		}
	}()

	fmt.Printf("Using XInput device %s (no root access needed)\n", id)
	fmt.Println("Side-button scrolling is active: Back = up, Forward = down")
	fmt.Println("Press Ctrl+C to stop and restore the original button mapping.")

	interrupt := make(chan os.Signal, 1)
	// Terminal emulators commonly send SIGHUP when their window is closed.
	// Handling it here ensures the original Back/Forward mapping is restored.
	signal.Notify(interrupt, os.Interrupt, syscall.SIGTERM, syscall.SIGHUP)
	<-interrupt
	signal.Stop(interrupt)
	return nil
}
