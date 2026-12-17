import time
n=10000000
t0=time.perf_counter()
s=0.0
for i in range(n): s+=1.0/(i+1)
print(int(s*1e9), "%.2f"%((time.perf_counter()-t0)*1000))
