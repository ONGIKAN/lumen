def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
def qs(a,lo,hi)
  while lo<hi
    p=a[(lo+hi)/2]; i=lo; j=hi
    while i<=j
      i+=1 while a[i]<p
      j-=1 while a[j]>p
      if i<=j then a[i],a[j]=a[j],a[i]; i+=1; j-=1 end
    end
    if j-lo<hi-i then (qs(a,lo,j) if lo<j); lo=i else (qs(a,i,hi) if i<hi); hi=j end
  end
end
n=100000; x=12345
a=Array.new(n,0)
n.times{|i| x=(x*1103515245+12345)&0x7fffffff; a[i]=x%100000 }
t0=now
qs(a,0,n-1)
s=0; (0...n).step(997){|i| s+=a[i] }
printf("%d %.2f\n", s, (now-t0)*1000)
