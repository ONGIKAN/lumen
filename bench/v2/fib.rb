def now; Process.clock_gettime(Process::CLOCK_MONOTONIC); end
def fib(n); n<2 ? n : fib(n-1)+fib(n-2); end
t0=now
r=fib(32)
printf("%d %.3f\n", r, (now-t0)*1000)
