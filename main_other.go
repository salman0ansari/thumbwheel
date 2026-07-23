//go:build !linux

package main

import "fmt"

func main() {
	fmt.Println("thumbwheel currently supports Linux only.")
}
