#include <stdio.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
static long long a[100000];
static void qs(int lo,int hi){
  while(lo<hi){
    long long p=a[(lo+hi)>>1]; int i=lo,j=hi;
    while(i<=j){ while(a[i]<p)i++; while(a[j]>p)j--;
      if(i<=j){long long t=a[i];a[i]=a[j];a[j]=t;i++;j--;} }
    if(j-lo<hi-i){ if(lo<j)qs(lo,j); lo=i; } else { if(i<hi)qs(i,hi); hi=j; }
  }
}
int main(void){
  const int n=100000; long long x=12345;
  for(int i=0;i<n;i++){x=(x*1103515245+12345)&0x7fffffff;a[i]=x%100000;}
  double t0=now_ms();
  qs(0,n-1);
  long long s=0; for(int i=0;i<n;i+=997) s+=a[i];
  double ms=now_ms()-t0;
  printf("%lld %.2f\n", s, ms);
  return 0;
}
