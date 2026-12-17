package main

import "fmt"

func main() {
	n := 2000000
	a := make([]int64, n)
	for i := 0; i < n; i++ {
		a[i] = int64(i % 97)
	}
	var s int64
	for i := 0; i < n; i++ {
		s += a[i]
	}
	fmt.Println(s)
}
