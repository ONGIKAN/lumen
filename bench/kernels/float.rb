def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
n=10000000
t0=now
s=0.0
n.times{|i| s+=1.0/(i+1) }
printf("%d %.2f\n", (s*1e9).to_i, (now-t0)*1000)
