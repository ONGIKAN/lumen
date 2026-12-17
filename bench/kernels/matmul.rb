def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
n=192; nn=n*n
a=Array.new(nn); b=Array.new(nn); c=Array.new(nn,0.0)
nn.times{|i| a[i]=((i*37)%1000).to_f; b[i]=((i*91)%1000).to_f }
t0=now
n.times{|r| n.times{|col|
  acc=0.0
  n.times{|k| acc+=a[r*n+k]*b[k*n+col] }
  c[r*n+col]=acc } }
tot=0.0; c.each{|v| tot+=v }
printf("%d %.2f\n", tot.to_i, (now-t0)*1000)
