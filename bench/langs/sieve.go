package main

import "fmt"

func main() {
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
	fmt.Println(cnt)
}
