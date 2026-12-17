def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
m=(ENV["LMBENCH_M"]||"1000").to_i
t0=now
s=0
i=1
while i<=20000000
  s+=(i*37)%m
  i+=1
end
printf("%d %.3f\n", s, (now-t0)*1000)
