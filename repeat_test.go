package main

import (
	"errors"
	"testing"
	"time"
)

func receiveDirection(t *testing.T, events <-chan int, timeout time.Duration) int {
	t.Helper()
	select {
	case direction := <-events:
		return direction
	case <-time.After(timeout):
		t.Fatal("timed out waiting for a scroll event")
		return 0
	}
}

func TestScrollRepeaterClickEmitsOnce(t *testing.T) {
	events := make(chan int, 8)
	repeater := newScrollRepeater(60*time.Millisecond, 10*time.Millisecond, func(direction int) error {
		events <- direction
		return nil
	})
	defer repeater.close()

	repeater.set(1, true)
	if direction := receiveDirection(t, events, 100*time.Millisecond); direction != 1 {
		t.Fatalf("unexpected direction: %d", direction)
	}
	repeater.set(1, false)

	select {
	case direction := <-events:
		t.Fatalf("single click unexpectedly repeated in direction %d", direction)
	case <-time.After(90 * time.Millisecond):
	}
}

func TestScrollRepeaterRepeatsWhileHeld(t *testing.T) {
	events := make(chan int, 8)
	repeater := newScrollRepeater(20*time.Millisecond, 10*time.Millisecond, func(direction int) error {
		events <- direction
		return nil
	})
	defer repeater.close()

	repeater.set(-1, true)
	for index := 0; index < 3; index++ {
		if direction := receiveDirection(t, events, 100*time.Millisecond); direction != -1 {
			t.Fatalf("unexpected direction: %d", direction)
		}
	}
	repeater.set(-1, false)
}

func TestScrollRepeaterReportsEmitterErrors(t *testing.T) {
	expected := errors.New("emit failed")
	repeater := newScrollRepeater(time.Second, time.Second, func(int) error {
		return expected
	})
	defer repeater.close()

	repeater.set(1, true)
	select {
	case actual := <-repeater.errors:
		if !errors.Is(actual, expected) {
			t.Fatalf("unexpected error: %v", actual)
		}
	case <-time.After(100 * time.Millisecond):
		t.Fatal("timed out waiting for emitter error")
	}
}
