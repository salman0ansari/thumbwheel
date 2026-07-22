//go:build windows

package main

import (
	"flag"
	"fmt"
	"os"
	"syscall"
	"time"
	"unsafe"
)

const (
	whMouseLL       = 14
	wmXButtonDown   = 0x020B
	wmXButtonUp     = 0x020C
	wmXButtonDblClk = 0x020D
	hcAction        = 0
	xButton1        = 1
	xButton2        = 2
	inputMouse      = 0
	mouseEventWheel = 0x0800
	wheelDelta      = 120
)

var (
	user32              = syscall.NewLazyDLL("user32.dll")
	setWindowsHookEx    = user32.NewProc("SetWindowsHookExW")
	callNextHookEx      = user32.NewProc("CallNextHookEx")
	unhookWindowsHookEx = user32.NewProc("UnhookWindowsHookEx")
	getMessage          = user32.NewProc("GetMessageW")
	sendInput           = user32.NewProc("SendInput")
	hookCallback        uintptr
	scrollAmount        int32
	reverseButtons      bool
	wheelRepeater       *scrollRepeater
)

type point struct {
	x int32
	y int32
}

type message struct {
	hwnd    uintptr
	message uint32
	wParam  uintptr
	lParam  uintptr
	time    uint32
	pt      point
	private uint32
}

type lowLevelMouseHook struct {
	pt        point
	mouseData uint32
	flags     uint32
	time      uint32
	extraInfo uintptr
}

type mouseInput struct {
	dx        int32
	dy        int32
	mouseData uint32
	dwFlags   uint32
	time      uint32
	extraInfo uintptr
}

type input struct {
	typeID uint32
	mi     mouseInput
}

func emitWheel(delta int32) {
	event := input{
		typeID: inputMouse,
		mi: mouseInput{
			mouseData: uint32(delta),
			dwFlags:   mouseEventWheel,
		},
	}

	sendInput.Call(
		1,
		uintptr(unsafe.Pointer(&event)),
		unsafe.Sizeof(event),
	)
}

func mouseHook(code int, wParam uintptr, lParam uintptr) uintptr {
	if code == hcAction && (wParam == wmXButtonDown || wParam == wmXButtonUp || wParam == wmXButtonDblClk) {
		info := (*lowLevelMouseHook)(unsafe.Pointer(lParam))
		button := uint16(info.mouseData >> 16)

		if button == xButton1 || button == xButton2 {
			direction := 1
			if button == xButton2 {
				direction = -1
			}
			if reverseButtons {
				direction = -direction
			}
			if wParam == wmXButtonDown {
				wheelRepeater.set(direction, true)
			} else if wParam == wmXButtonUp {
				wheelRepeater.set(direction, false)
			}

			// Returning a non-zero value prevents browsers from receiving
			// the original Back/Forward mouse-button event.
			return 1
		}
	}

	next, _, _ := callNextHookEx.Call(0, uintptr(code), wParam, lParam)
	return next
}

func main() {
	lines := flag.Int("lines", 3, "approximate number of lines to scroll per click")
	reverse := flag.Bool("reverse", false, "swap the up and down directions")
	holdDelay := flag.Duration("hold-delay", 300*time.Millisecond, "delay before held-button scrolling repeats")
	repeatInterval := flag.Duration("repeat-interval", 60*time.Millisecond, "delay between held-button scroll events")
	flag.Parse()

	if *lines < 1 || *lines > 100 {
		fmt.Fprintln(os.Stderr, "-lines must be between 1 and 100")
		os.Exit(2)
	}
	if *holdDelay < 0 {
		fmt.Fprintln(os.Stderr, "-hold-delay must not be negative")
		os.Exit(2)
	}
	if *repeatInterval <= 0 {
		fmt.Fprintln(os.Stderr, "-repeat-interval must be greater than zero")
		os.Exit(2)
	}

	scrollAmount = int32(*lines * wheelDelta)
	reverseButtons = *reverse
	wheelRepeater = newScrollRepeater(*holdDelay, *repeatInterval, func(direction int) error {
		emitWheel(int32(direction) * scrollAmount)
		return nil
	})
	defer wheelRepeater.close()
	hookCallback = syscall.NewCallback(mouseHook)

	hook, _, hookErr := setWindowsHookEx.Call(whMouseLL, hookCallback, 0, 0)
	if hook == 0 {
		fmt.Fprintf(os.Stderr, "could not install mouse hook: %v\n", hookErr)
		os.Exit(1)
	}
	defer unhookWindowsHookEx.Call(hook)

	fmt.Printf("Side-button scrolling is active (%d lines per click).\n", *lines)
	fmt.Println("Back button: up | Forward button: down")
	fmt.Printf("Hold-to-scroll starts after %s and repeats every %s.\n", *holdDelay, *repeatInterval)
	fmt.Println("Keep this window open. Press Ctrl+C to stop.")

	var msg message
	for {
		result, _, getMessageErr := getMessage.Call(uintptr(unsafe.Pointer(&msg)), 0, 0, 0)
		if int32(result) == -1 {
			fmt.Fprintf(os.Stderr, "message loop failed: %v\n", getMessageErr)
			os.Exit(1)
		}
		if result == 0 {
			return
		}
	}
}
