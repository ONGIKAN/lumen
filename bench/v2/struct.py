import time
n=1000000
t0=time.perf_counter()
ps=[]
for i in range(n): ps.append([i,i*2])
s=0
for p in ps: s+=p[0]+p[1]
print(s, "%.2f"%((time.perf_counter()-t0)*1000))
