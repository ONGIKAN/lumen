import time
t0=time.perf_counter()
n,ks=1000000,2000
m={}
for i in range(n):
    k=i%ks
    m[k]=m.get(k,0)+1
s=0
for k in range(ks):
    s+=m.get(k,0)
print(s, "%.2f"%((time.perf_counter()-t0)*1000))
