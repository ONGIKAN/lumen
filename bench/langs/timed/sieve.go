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
		mark := make([]bool, n)
		var cnt int64
		for i := 2; i < n; i++ {
			if !mark[i] {
				cnt++
				for j := i * i; j < n; j += i {
					mark[j] = true
				}
			}
		}
		out = fmt.Sprintf("%d", cnt)
	}
fmt.Printf("%s %.3f\n", out, float64(time.Since(t0).Microseconds())/1000.0)
}
