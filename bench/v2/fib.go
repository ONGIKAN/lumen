package main

import (
	"fmt"
	"time"
)

func fib(n int64) int64 {
	if n < 2 {
		return n
	}
	return fib(n-1) + fib(n-2)
}

func main() {
	t0 := time.Now()
var out string
	{
		r := fib(32)
		out = fmt.Sprintf("%d", r)
	}
fmt.Printf("%s %.3f\n", out, float64(time.Since(t0).Microseconds())/1000.0)
}
