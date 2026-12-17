#include <stdio.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
int main(void){
  const int n=10000000;
  double t0=now_ms();
  double s=0.0;
  for(int i=0;i<n;i++) s+=1.0/(double)(i+1);
  double ms=now_ms()-t0;
  printf("%lld %.2f\n",(long long)(s*1e9),ms);
  return 0;
}
