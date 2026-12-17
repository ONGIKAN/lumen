package main
import ("fmt";"time")
type P struct{ x,y int64 }
func main(){
  n:=1000000
  t0:=time.Now()
  ps:=make([]P,n)
  for i:=0;i<n;i++{ ps[i]=P{int64(i),int64(i)*2} }
  var s int64; for _,p:=range ps { s+=p.x+p.y }
  fmt.Printf("%d %.2f\n", s, float64(time.Since(t0).Microseconds())/1000.0)
}
