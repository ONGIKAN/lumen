def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
n=2000000
mark=Array.new(n,false)
cnt=0
t0=now
i=2
while i<n
  if !mark[i]
    cnt+=1
    j=i*i
    while j<n
      mark[j]=true
      j+=i
    end
  end
  i+=1
end
printf("%d %.3f\n", cnt, (now-t0)*1000)
