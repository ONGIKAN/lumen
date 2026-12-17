def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
P=Struct.new(:x,:y)
n=1000000
t0=now
ps=Array.new(n){|i| P.new(i,i*2) }
s=0; ps.each{|p| s+=p.x+p.y }
printf("%d %.2f\n", s, (now-t0)*1000)
