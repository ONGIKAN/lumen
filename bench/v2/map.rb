def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
t0=now
n=1000000; ks=2000
m={}
n.times{|i| k=i%ks; m[k]=(m[k]||0)+1 }
s=0; ks.times{|k| s+=m[k]||0 }
printf("%d %.2f\n", s, (now-t0)*1000)
