package main
import ("fmt";"time")
func main(){
  n:=192; nn:=n*n
  a:=make([]float64,nn); b:=make([]float64,nn); c:=make([]float64,nn)
  for i:=0;i<nn;i++{ a[i]=float64((i*37)%1000); b[i]=float64((i*91)%1000) }
  t0:=time.Now()
  for r:=0;r<n;r++{ for col:=0;col<n;col++{
    acc:=0.0; for k:=0;k<n;k++{ acc+=a[r*n+k]*b[k*n+col] }; c[r*n+col]=acc } }
  tot:=0.0; for _,v:=range c { tot+=v }
  fmt.Printf("%d %.2f\n", int64(tot), float64(time.Since(t0).Microseconds())/1000.0)
}
