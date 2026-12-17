package main

import "fmt"

func main() {
	var s int64
	for i := int64(1); i <= 20000000; i++ {
		s += (i * 37) % 1000
	}
	fmt.Println(s)
}
