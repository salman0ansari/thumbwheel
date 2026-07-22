//go:build !windows && !linux

package main

import "fmt"

func main() {
	fmt.Println("thumbwheel currently supports Windows and Linux only.")
}
