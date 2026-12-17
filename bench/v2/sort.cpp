#include <cstdio>
#include <vector>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
static long long* A;
static void qs(long long lo,long long hi){
  while(lo<hi){ long long p=A[(lo+hi)>>1], i=lo, j=hi;
    while(i<=j){ while(A[i]<p)i++; while(A[j]>p)j--;
      if(i<=j){ long long t=A[i];A[i]=A[j];A[j]=t;i++;j--; } }
    if(j-lo<hi-i){ if(lo<j)qs(lo,j); lo=i; } else { if(i<hi)qs(i,hi); hi=j; } }
}
int main(){
  const int n=100000; long long x=12345;
  std::vector<long long> a(n);
  for(int i=0;i<n;i++){ x=(x*1103515245+12345)&0x7fffffff; a[i]=x%100000; }
  A=a.data();
  double t0=now_ms();
  qs(0,n-1);
  long long s=0; for(int i=0;i<n;i+=997) s+=a[i];
  std::printf("%lld %.3f\n", s, now_ms()-t0);
  return 0;
}
