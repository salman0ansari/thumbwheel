package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"sort"
	"sync"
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

type virtualMouseWriter struct {
	file *os.File
	mu   sync.Mutex
}

func (writer *virtualMouseWriter) write(event *inputEvent) error {
	writer.mu.Lock()
	defer writer.mu.Unlock()
	return writeAll(writer.file, bytesOf(event))
}

func (writer *virtualMouseWriter) scroll(delta int32) error {
	now := syscall.NsecToTimeval(time.Now().UnixNano())
	wheel := inputEvent{time: now, type_: evRel, code: relWheel, value: delta}
	syncEvent := inputEvent{time: now, type_: evSyn}

	writer.mu.Lock()
	defer writer.mu.Unlock()
	if err := writeAll(writer.file, bytesOf(&wheel)); err != nil {
		return err
	}
	return writeAll(writer.file, bytesOf(&syncEvent))
}

func runEvdev(
	ctx context.Context,
	source,
	virtual *os.File,
	steps int32,
	reverse bool,
	holdDelay time.Duration,
	repeatInterval time.Duration,
) error {
	writer := &virtualMouseWriter{file: virtual}
	repeater := newScrollRepeater(holdDelay, repeatInterval, func(direction int) error {
		if err := writer.scroll(int32(direction) * steps); err != nil {
			return fmt.Errorf("write scroll event: %w", err)
		}
		return nil
	})
	defer repeater.close()

	events := make(chan inputEvent, 64)
	readErrors := make(chan error, 1)
	go func() {
		for {
			var event inputEvent
			if _, err := io.ReadFull(source, bytesOf(&event)); err != nil {
				select {
				case readErrors <- fmt.Errorf("read mouse events: %w", err):
				case <-ctx.Done():
				}
				return
			}
			select {
			case events <- event:
			case <-ctx.Done():
				return
			}
		}
	}()

	for {
		select {
		case <-ctx.Done():
			return nil
		case err := <-readErrors:
			if ctx.Err() != nil {
				return nil
			}
			return err
		case err := <-repeater.errors:
			return err
		case event := <-events:
			if event.type_ == evKey && (isUpButton(event.code) || isDownButton(event.code)) {
				// Swallow press, release, and any hardware repeat events. The
				// repeater emits a complete wheel/SYN frame for each scroll step.
				direction := 1
				if isDownButton(event.code) {
					direction = -1
				}
				if reverse {
					direction = -direction
				}
				if event.value == 1 {
					repeater.set(direction, true)
				} else if event.value == 0 {
					repeater.set(direction, false)
				}
				continue
			}

			// Mouse devices sometimes send EV_MSC scan metadata. It is not needed
			// by the virtual mouse, so relay only its declared event types.
			if event.type_ == evSyn || event.type_ == evKey || event.type_ == evRel {
				if err := writer.write(&event); err != nil {
					return fmt.Errorf("relay mouse event: %w", err)
				}
			}
		}
	}
}

func runEvdevBackend(ctx context.Context, settings settings) error {
	devicePath, err := chooseDevice(settings.DevicePath)
	if err != nil {
		return err
	}

	source, err := os.OpenFile(devicePath, os.O_RDONLY, 0)
	if err != nil {
		return fmt.Errorf("open %s: %w", devicePath, err)
	}
	defer source.Close()

	virtual, err := createVirtualMouse()
	if err != nil {
		return err
	}
	defer func() {
		_ = ioctl(virtual.Fd(), uiDevDestroy, 0)
		_ = virtual.Close()
	}()

	if err := ioctl(source.Fd(), eviocGrab, 1); err != nil {
		return fmt.Errorf("grab %s: %w", devicePath, err)
	}
	defer ioctl(source.Fd(), eviocGrab, 0)

	finished := make(chan struct{})
	defer close(finished)
	go func() {
		select {
		case <-ctx.Done():
			// Closing the input device unblocks the pending evdev read so the
			// backend can release its grab immediately.
			_ = source.Close()
		case <-finished:
		}
	}()

	holdDelay, repeatInterval, err := settings.durations()
	if err != nil {
		return err
	}
	return runEvdev(ctx, source, virtual, int32(settings.Steps), settings.Reverse, holdDelay, repeatInterval)
}

func runBackend(ctx context.Context, settings settings) error {
	if err := settings.validate(); err != nil {
		return err
	}
	useXInput := settings.Backend == "xinput"
	if settings.Backend == "auto" && os.Getenv("DISPLAY") != "" {
		_, xinputErr := exec.LookPath("xinput")
		useXInput = xinputErr == nil
	}
	if useXInput {
		return runXInput(ctx, settings)
	}
	return runEvdevBackend(ctx, settings)
}

func applyCLIOverrides(settings *settings) error {
	backendFlag := flag.String("backend", "", "input backend: auto, xinput, or evdev")
	xidFlag := flag.String("xid", "", "XInput device ID (auto-detected if unique)")
	deviceFlag := flag.String("device", "", "physical mouse event device (auto-detected if unique)")
	stepsFlag := flag.Int("steps", 0, "wheel steps emitted per side-button click")
	reverseFlag := flag.Bool("reverse", false, "swap the up and down directions")
	holdDelayFlag := flag.Duration("hold-delay", -1, "delay before held-button scrolling repeats")
	repeatIntervalFlag := flag.Duration("repeat-interval", -1, "delay between held-button scroll events")
	noTrayFlag := flag.Bool("no-tray", false, "run without the desktop interface")
	minimizedFlag := flag.Bool("minimized", false, "start hidden (used by autostart)")
	flag.Parse()

	if *backendFlag != "" {
		settings.Backend = *backendFlag
	}
	if *xidFlag != "" {
		settings.XInputDeviceID = *xidFlag
	}
	if *deviceFlag != "" {
		settings.DevicePath = *deviceFlag
	}
	if *stepsFlag != 0 {
		settings.Steps = *stepsFlag
	}
	if *reverseFlag {
		settings.Reverse = true
	}
	if *holdDelayFlag >= 0 {
		settings.HoldDelay = holdDelayFlag.String()
	}
	if *repeatIntervalFlag >= 0 {
		settings.RepeatInterval = repeatIntervalFlag.String()
	}
	if err := settings.validate(); err != nil {
		return err
	}
	if *noTrayFlag {
		return runWithoutDesktop(*settings)
	}
	return runDesktop(*settings, *minimizedFlag)
}

func runWithoutDesktop(settings settings) error {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM, syscall.SIGHUP)
	defer stop()
	return runBackend(ctx, settings)
}

func main() {
	settings, err := loadSettings()
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if err := applyCLIOverrides(&settings); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
