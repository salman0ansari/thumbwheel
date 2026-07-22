//go:build linux

package main

import (
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"sort"
	"syscall"
	"time"
	"unsafe"
)

const (
	evSyn = 0x00
	evKey = 0x01
	evRel = 0x02

	relX      = 0x00
	relY      = 0x01
	relWheel  = 0x08
	relHWheel = 0x06

	btnLeft    = 0x110
	btnRight   = 0x111
	btnMiddle  = 0x112
	btnSide    = 0x113
	btnExtra   = 0x114
	btnForward = 0x115
	btnBack    = 0x116
	btnTask    = 0x117

	busUSB = 0x03

	eviocGrab    = 0x40044590
	uiSetEvBit   = 0x40045564
	uiSetKeyBit  = 0x40045565
	uiSetRelBit  = 0x40045566
	uiDevCreate  = 0x00005501
	uiDevDestroy = 0x00005502
)

type inputEvent struct {
	time  syscall.Timeval
	type_ uint16
	code  uint16
	value int32
}

type inputID struct {
	busType uint16
	vendor  uint16
	product uint16
	version uint16
}

// This is the legacy uinput_user_dev structure. It remains supported by the
// Linux kernel and avoids requiring any external Go packages.
type uinputUserDev struct {
	name         [80]byte
	id           inputID
	ffEffectsMax uint32
	absMax       [64]int32
	absMin       [64]int32
	absFuzz      [64]int32
	absFlat      [64]int32
}

func ioctl(fd uintptr, request uintptr, value uintptr) error {
	_, _, errno := syscall.Syscall(syscall.SYS_IOCTL, fd, request, value)
	if errno != 0 {
		return errno
	}
	return nil
}

func bytesOf[T any](value *T) []byte {
	return unsafe.Slice((*byte)(unsafe.Pointer(value)), int(unsafe.Sizeof(*value)))
}

func writeAll(file *os.File, data []byte) error {
	for len(data) > 0 {
		n, err := file.Write(data)
		if err != nil {
			return err
		}
		data = data[n:]
	}
	return nil
}

func createVirtualMouse() (*os.File, error) {
	file, err := os.OpenFile("/dev/uinput", os.O_WRONLY|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, fmt.Errorf("open /dev/uinput: %w", err)
	}
	fail := func(err error) (*os.File, error) {
		file.Close()
		return nil, err
	}

	for _, eventType := range []uintptr{evSyn, evKey, evRel} {
		if err := ioctl(file.Fd(), uiSetEvBit, eventType); err != nil {
			return fail(fmt.Errorf("enable event type %d: %w", eventType, err))
		}
	}

	for code := uintptr(btnLeft); code <= btnTask; code++ {
		if err := ioctl(file.Fd(), uiSetKeyBit, code); err != nil {
			return fail(fmt.Errorf("enable button %#x: %w", code, err))
		}
	}

	// Enable the standard relative axes plus the newer high-resolution wheel
	// axes. Unsupported/unused axes do no harm.
	for code := uintptr(relX); code <= 0x0c; code++ {
		if err := ioctl(file.Fd(), uiSetRelBit, code); err != nil {
			return fail(fmt.Errorf("enable relative axis %#x: %w", code, err))
		}
	}

	var device uinputUserDev
	copy(device.name[:], "thumbwheel virtual mouse")
	device.id = inputID{busType: busUSB, vendor: 0x1209, product: 0xB751, version: 1}
	if err := writeAll(file, bytesOf(&device)); err != nil {
		return fail(fmt.Errorf("configure virtual mouse: %w", err))
	}
	if err := ioctl(file.Fd(), uiDevCreate, 0); err != nil {
		return fail(fmt.Errorf("create virtual mouse: %w", err))
	}

	// Give udev/libinput a moment to notice the new device before grabbing the
	// physical one, which avoids a brief loss of pointer input.
	time.Sleep(250 * time.Millisecond)
	return file, nil
}

func candidateDevices() []string {
	patterns := []string{
		"/dev/input/by-id/*-event-mouse",
		"/dev/input/by-path/*-event-mouse",
	}
	seen := make(map[string]bool)
	var result []string
	for _, pattern := range patterns {
		matches, _ := filepath.Glob(pattern)
		for _, match := range matches {
			resolved, err := filepath.EvalSymlinks(match)
			if err != nil || seen[resolved] {
				continue
			}
			seen[resolved] = true
			result = append(result, match)
		}
		if len(result) > 0 {
			break
		}
	}
	sort.Strings(result)
	return result
}

func chooseDevice(requested string) (string, error) {
	if requested != "" {
		return requested, nil
	}
	candidates := candidateDevices()
	switch len(candidates) {
	case 0:
		return "", errors.New("no mouse found; pass its event device with -device /dev/input/eventN")
	case 1:
		return candidates[0], nil
	default:
		return "", fmt.Errorf("multiple mice found; choose one with -device:\n  %s", joinLines(candidates))
	}
}

func joinLines(values []string) string {
	result := ""
	for i, value := range values {
		if i > 0 {
			result += "\n  "
		}
		result += value
	}
	return result
}

func isUpButton(code uint16) bool {
	return code == btnSide || code == btnBack
}

func isDownButton(code uint16) bool {
	return code == btnExtra || code == btnForward
}

func run(source, virtual *os.File, steps int32, reverse bool) error {
	var event inputEvent
	for {
		_, err := io.ReadFull(source, bytesOf(&event))
		if err != nil {
			return fmt.Errorf("read mouse events: %w", err)
		}

		if event.type_ == evKey && (isUpButton(event.code) || isDownButton(event.code)) {
			// Swallow both press and release. On press, substitute a wheel event;
			// the physical device's following SYN_REPORT is relayed below.
			if event.value == 1 {
				delta := steps
				if isDownButton(event.code) {
					delta = -delta
				}
				if reverse {
					delta = -delta
				}
				event.type_ = evRel
				event.code = relWheel
				event.value = delta
				if err := writeAll(virtual, bytesOf(&event)); err != nil {
					return fmt.Errorf("write scroll event: %w", err)
				}
			}
			continue
		}

		// Mouse devices sometimes send EV_MSC scan metadata. It is not needed
		// by the virtual mouse, so relay only its declared event types.
		if event.type_ == evSyn || event.type_ == evKey || event.type_ == evRel {
			if err := writeAll(virtual, bytesOf(&event)); err != nil {
				return fmt.Errorf("relay mouse event: %w", err)
			}
		}
	}
}

func main() {
	backendFlag := flag.String("backend", "auto", "input backend: auto, xinput, or evdev")
	xidFlag := flag.String("xid", "", "XInput device ID (auto-detected if unique)")
	deviceFlag := flag.String("device", "", "physical mouse event device (auto-detected if unique)")
	stepsFlag := flag.Int("steps", 1, "wheel steps emitted per side-button click")
	reverseFlag := flag.Bool("reverse", false, "swap the up and down directions")
	flag.Parse()
	if *stepsFlag < 1 || *stepsFlag > 100 {
		fmt.Fprintln(os.Stderr, "-steps must be between 1 and 100")
		os.Exit(2)
	}
	if *backendFlag != "auto" && *backendFlag != "xinput" && *backendFlag != "evdev" {
		fmt.Fprintln(os.Stderr, "-backend must be auto, xinput, or evdev")
		os.Exit(2)
	}

	useXInput := *backendFlag == "xinput"
	if *backendFlag == "auto" && os.Getenv("DISPLAY") != "" {
		_, xinputErr := exec.LookPath("xinput")
		useXInput = xinputErr == nil
	}
	if useXInput {
		if *stepsFlag != 1 {
			fmt.Fprintln(os.Stderr, "-steps is available only with -backend evdev")
			os.Exit(2)
		}
		if err := runXInput(*xidFlag, *reverseFlag); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return
	}

	devicePath, err := chooseDevice(*deviceFlag)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}

	source, err := os.OpenFile(devicePath, os.O_RDONLY, 0)
	if err != nil {
		fmt.Fprintf(os.Stderr, "open %s: %v\n", devicePath, err)
		fmt.Fprintln(os.Stderr, "Run as root, or grant your user access to the input and uinput devices.")
		os.Exit(1)
	}
	defer source.Close()

	virtual, err := createVirtualMouse()
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		fmt.Fprintln(os.Stderr, "Run as root, or grant your user access to the input and uinput devices.")
		os.Exit(1)
	}
	defer func() {
		ioctl(virtual.Fd(), uiDevDestroy, 0)
		virtual.Close()
	}()

	if err := ioctl(source.Fd(), eviocGrab, 1); err != nil {
		fmt.Fprintf(os.Stderr, "grab %s: %v\n", devicePath, err)
		os.Exit(1)
	}
	defer ioctl(source.Fd(), eviocGrab, 0)

	interrupt := make(chan os.Signal, 1)
	signal.Notify(interrupt, os.Interrupt, syscall.SIGTERM, syscall.SIGHUP)
	go func() {
		<-interrupt
		ioctl(source.Fd(), eviocGrab, 0)
		ioctl(virtual.Fd(), uiDevDestroy, 0)
		os.Exit(0)
	}()

	fmt.Printf("Using %s\n", devicePath)
	fmt.Println("Side-button scrolling is active: Back = up, Forward = down")
	fmt.Println("Press Ctrl+C to stop and restore normal mouse handling.")
	if err := run(source, virtual, int32(*stepsFlag), *reverseFlag); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
