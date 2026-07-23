package main

import (
	"context"
	"fmt"
	"sync"
)

type backendState int

const (
	backendStopped backendState = iota
	backendStarting
	backendRunning
	backendStopping
)

type backendStatus struct {
	State backendState
	Err   error
}

type backendController struct {
	mu      sync.Mutex
	state   backendState
	err     error
	cancel  context.CancelFunc
	done    chan struct{}
	updates chan backendStatus
}

func newBackendController() *backendController {
	return &backendController{updates: make(chan backendStatus, 8)}
}

func (controller *backendController) Status() backendStatus {
	controller.mu.Lock()
	defer controller.mu.Unlock()
	return backendStatus{State: controller.state, Err: controller.err}
}

func (controller *backendController) Updates() <-chan backendStatus {
	return controller.updates
}

func (controller *backendController) notifyLocked() {
	status := backendStatus{State: controller.state, Err: controller.err}
	select {
	case controller.updates <- status:
	default:
		select {
		case <-controller.updates:
		default:
		}
		controller.updates <- status
	}
}

func (controller *backendController) Start(settings settings) error {
	if err := settings.validate(); err != nil {
		return err
	}

	controller.mu.Lock()
	if controller.state != backendStopped {
		controller.mu.Unlock()
		return fmt.Errorf("side-button scrolling is already active")
	}
	ctx, cancel := context.WithCancel(context.Background())
	controller.state = backendStarting
	controller.err = nil
	controller.cancel = cancel
	controller.done = make(chan struct{})
	done := controller.done
	controller.notifyLocked()
	controller.mu.Unlock()

	go func() {
		controller.mu.Lock()
		controller.state = backendRunning
		controller.notifyLocked()
		controller.mu.Unlock()

		err := runBackend(ctx, settings)
		controller.mu.Lock()
		if ctx.Err() != nil {
			err = nil
		}
		controller.state = backendStopped
		controller.err = err
		controller.cancel = nil
		controller.done = nil
		close(done)
		controller.notifyLocked()
		controller.mu.Unlock()
	}()
	return nil
}

func (controller *backendController) Stop() {
	controller.mu.Lock()
	if controller.state == backendStopped {
		controller.mu.Unlock()
		return
	}
	controller.state = backendStopping
	controller.notifyLocked()
	cancel := controller.cancel
	done := controller.done
	controller.mu.Unlock()

	if cancel != nil {
		cancel()
	}
	if done != nil {
		<-done
	}
}
