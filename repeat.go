package main

import (
	"sync"
	"time"
)

type repeatCommand struct {
	direction int
	pressed   bool
}

// scrollRepeater emits once on press, then repeats after holdDelay until the
// matching button is released. A new direction replaces the currently held
// direction, which keeps simultaneous side-button presses deterministic.
type scrollRepeater struct {
	commands chan repeatCommand
	errors   chan error
	done     chan struct{}
	stopped  chan struct{}
	stopOnce sync.Once
}

func newScrollRepeater(
	holdDelay time.Duration,
	repeatInterval time.Duration,
	emit func(direction int) error,
) *scrollRepeater {
	repeater := &scrollRepeater{
		commands: make(chan repeatCommand, 64),
		errors:   make(chan error, 1),
		done:     make(chan struct{}),
		stopped:  make(chan struct{}),
	}
	go repeater.run(holdDelay, repeatInterval, emit)
	return repeater
}

func (repeater *scrollRepeater) set(direction int, pressed bool) bool {
	select {
	case repeater.commands <- repeatCommand{direction: direction, pressed: pressed}:
		return true
	case <-repeater.stopped:
		return false
	}
}

func (repeater *scrollRepeater) close() {
	repeater.stopOnce.Do(func() {
		close(repeater.done)
	})
	<-repeater.stopped
}

func (repeater *scrollRepeater) run(
	holdDelay time.Duration,
	repeatInterval time.Duration,
	emit func(direction int) error,
) {
	defer close(repeater.stopped)

	timer := time.NewTimer(time.Hour)
	if !timer.Stop() {
		<-timer.C
	}
	var timerC <-chan time.Time
	activeDirection := 0

	stopTimer := func() {
		if timerC == nil {
			return
		}
		if !timer.Stop() {
			select {
			case <-timer.C:
			default:
			}
		}
		timerC = nil
	}
	resetTimer := func(delay time.Duration) {
		stopTimer()
		timer.Reset(delay)
		timerC = timer.C
	}
	emitScroll := func(direction int) bool {
		if err := emit(direction); err != nil {
			select {
			case repeater.errors <- err:
			default:
			}
			return false
		}
		return true
	}

	for {
		select {
		case <-repeater.done:
			stopTimer()
			return
		case command := <-repeater.commands:
			if command.pressed {
				if activeDirection == command.direction {
					continue
				}
				activeDirection = command.direction
				if !emitScroll(activeDirection) {
					stopTimer()
					return
				}
				resetTimer(holdDelay)
				continue
			}
			if activeDirection == command.direction {
				activeDirection = 0
				stopTimer()
			}
		case <-timerC:
			timerC = nil
			if activeDirection == 0 {
				continue
			}
			if !emitScroll(activeDirection) {
				return
			}
			resetTimer(repeatInterval)
		}
	}
}
