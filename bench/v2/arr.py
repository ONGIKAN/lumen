import time
t0 = time.perf_counter()
n = 2000000
a = [0] * n
for i in range(n):
    a[i] = i % 97
s = 0
for i in range(n):
    s += a[i]
print(s, round((time.perf_counter() - t0) * 1000, 3))
