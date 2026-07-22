//go:build linux

package main

import "testing"

func TestRawButtonParser(t *testing.T) {
	lines := []string{
		"EVENT type 15 (RawButtonPress)",
		"    device: 2 (10)",
		"    time: 12345",
		"    detail: 8",
	}

	var parser rawButtonParser
	for index, line := range lines {
		event, ok := parser.consume(line)
		if index < len(lines)-1 && ok {
			t.Fatalf("line %d unexpectedly produced an event: %#v", index, event)
		}
		if index == len(lines)-1 {
			if !ok {
				t.Fatal("detail line did not produce an event")
			}
			if event.deviceID != "10" || event.button != 8 || !event.pressed {
				t.Fatalf("unexpected event: %#v", event)
			}
		}
	}
}

func TestRawButtonParserReadsRelease(t *testing.T) {
	lines := []string{
		"EVENT type 16 (RawButtonRelease)",
		"    device: 2 (10)",
		"    detail: 9",
	}

	var parser rawButtonParser
	for index, line := range lines {
		event, ok := parser.consume(line)
		if index < len(lines)-1 && ok {
			t.Fatalf("line %d unexpectedly produced an event: %#v", index, event)
		}
		if index == len(lines)-1 {
			if !ok {
				t.Fatal("release detail did not produce an event")
			}
			if event.deviceID != "10" || event.button != 9 || event.pressed {
				t.Fatalf("unexpected release event: %#v", event)
			}
		}
	}
}
