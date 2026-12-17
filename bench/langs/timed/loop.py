import os, time
t0 = time.perf_counter()
m = int(os.environ.get("LMBENCH_M") or 1000)
s = 0
for i in range(1, 20000001):
    s += (i * 37) % m
print(s, round((time.perf_counter() - t0) * 1000, 3))
