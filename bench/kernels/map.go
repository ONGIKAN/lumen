package main
import ("fmt";"time")
func main(){
  n,ks:=1000000,2000
  t0:=time.Now()
  m:=make(map[int64]int64)
  for i:=0;i<n;i++{ k:=int64(i%ks); m[k]=m[k]+1 }
  var s int64
  for k:=0;k<ks;k++{ s+=m[int64(k)] }
  fmt.Printf("%d %.2f\n", s, float64(time.Since(t0).Microseconds())/1000.0)
}
