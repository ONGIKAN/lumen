package main
import ("fmt";"time")
func main(){
  n:=10000000
  t0:=time.Now()
  s:=0.0
  for i:=0;i<n;i++{ s+=1.0/float64(i+1) }
  fmt.Printf("%d %.2f\n", int64(s*1e9), float64(time.Since(t0).Microseconds())/1000.0)
}
