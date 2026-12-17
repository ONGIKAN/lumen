import time,sys
sys.setrecursionlimit(10000)
def qs(a,lo,hi):
    while lo<hi:
        p=a[(lo+hi)//2]; i,j=lo,hi
        while i<=j:
            while a[i]<p: i+=1
            while a[j]>p: j-=1
            if i<=j:
                a[i],a[j]=a[j],a[i]; i+=1; j-=1
        if j-lo<hi-i:
            if lo<j: qs(a,lo,j)
            lo=i
        else:
            if i<hi: qs(a,i,hi)
            hi=j
n=100000; x=12345
a=[0]*n
for i in range(n):
    x=(x*1103515245+12345)&0x7fffffff
    a[i]=x%100000
t0=time.perf_counter()
qs(a,0,n-1)
s=0
for i in range(0,n,997): s+=a[i]
print(s, "%.2f"%((time.perf_counter()-t0)*1000))
