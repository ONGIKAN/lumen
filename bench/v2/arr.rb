def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
n=2000000
a=Array.new(n,0)
t0=now
i=0
while i<n
  a[i]=i%97
  i+=1
end
s=0
i=0
while i<n
  s+=a[i]
  i+=1
end
printf("%d %.3f\n", s, (now-t0)*1000)
