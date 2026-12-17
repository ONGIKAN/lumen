#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
// 简易开放寻址哈希表：int -> int
#define CAP 4096
static long long keys[CAP]; static long long vals[CAP]; static int used[CAP];
static int slot(long long k){unsigned long long h=(unsigned long long)k*0x9E3779B97F4A7C15ULL;h^=h>>29;return (int)(h&(CAP-1));}
static long long get(long long k){int i=slot(k);while(used[i]){if(keys[i]==k)return vals[i];i=(i+1)&(CAP-1);}return 0;}
static void put(long long k,long long v){int i=slot(k);while(used[i]){if(keys[i]==k){vals[i]=v;return;}i=(i+1)&(CAP-1);}used[i]=1;keys[i]=k;vals[i]=v;}
int main(void){
  const int n=1000000; const int ks=2000;
  double t0=now_ms();
  for(int i=0;i<n;i++){long long k=i%ks;put(k,get(k)+1);}
  long long s=0; for(int k=0;k<ks;k++) s+=get(k);
  double ms=now_ms()-t0;
  printf("%lld %.2f\n", s, ms);
  return 0;
}
