package main

import (
	"fmt"
	"time"
)

func main() {
	t0 := time.Now()
var out string
	{
		n := 2000000
		a := make([]int64, n)
		for i := 0; i < n; i++ {
			a[i] = int64(i % 97)
		}
		var s int64
		for i := 0; i < n; i++ {
			s += a[i]
		}
		out = fmt.Sprintf("%d", s)
	}
fmt.Printf("%s %.3f\n", out, float64(time.Since(t0).Microseconds())/1000.0)
}
