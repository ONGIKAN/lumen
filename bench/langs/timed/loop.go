package main

import (
	"fmt"
	"os"
	"strconv"
	"time"
)

func main() {
	t0 := time.Now()
	m := int64(1000)
	if v := os.Getenv("LMBENCH_M"); v != "" {
		if p, err := strconv.ParseInt(v, 10, 64); err == nil {
			m = p
		}
	}
	var s int64
	for i := int64(1); i <= 20000000; i++ {
		s += (i * 37) % m
	}
	fmt.Printf("%d %.3f\n", s, float64(time.Since(t0).Microseconds())/1000.0)
}
