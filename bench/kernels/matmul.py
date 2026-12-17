import time
n=192; nn=n*n
a=[0.0]*nn; b=[0.0]*nn; c=[0.0]*nn
for i in range(nn):
    a[i]=float((i*37)%1000); b[i]=float((i*91)%1000)
t0=time.perf_counter()
for r in range(n):
    for col in range(n):
        acc=0.0
        for k in range(n): acc+=a[r*n+k]*b[k*n+col]
        c[r*n+col]=acc
tot=0.0
for v in c: tot+=v
print(int(tot), "%.2f"%((time.perf_counter()-t0)*1000))
