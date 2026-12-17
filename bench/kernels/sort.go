package main
import ("fmt";"time")
var a []int64
func qs(lo,hi int){
  for lo<hi {
    p:=a[(lo+hi)/2]; i,j:=lo,hi
    for i<=j { for a[i]<p {i++}; for a[j]>p {j--}
      if i<=j { a[i],a[j]=a[j],a[i]; i++; j-- } }
    if j-lo<hi-i { if lo<j {qs(lo,j)}; lo=i } else { if i<hi {qs(i,hi)}; hi=j }
  }
}
func main(){
  n:=100000; x:=int64(12345)
  a=make([]int64,n)
  for i:=0;i<n;i++{ x=(x*1103515245+12345)&0x7fffffff; a[i]=x%100000 }
  t0:=time.Now()
  qs(0,n-1)
  var s int64; for i:=0;i<n;i+=997{ s+=a[i] }
  fmt.Printf("%d %.2f\n", s, float64(time.Since(t0).Microseconds())/1000.0)
}
