import time
t0 = time.perf_counter()
n = 2000000
mark = bytearray(n)
cnt = 0
for i in range(2, n):
    if mark[i] == 0:
        cnt += 1
        for j in range(i * i, n, i):
            mark[j] = 1
print(cnt, round((time.perf_counter() - t0) * 1000, 3))
