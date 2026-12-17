#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
typedef struct {long long x,y;} P;
int main(void){
  const int n=1000000;
  double t0=now_ms();
  P* ps=(P*)malloc(sizeof(P)*n);
  for(int i=0;i<n;i++){ps[i].x=i;ps[i].y=(long long)i*2;}
  long long s=0; for(int i=0;i<n;i++) s+=ps[i].x+ps[i].y;
  double ms=now_ms()-t0;
  free(ps);
  printf("%lld %.2f\n", s, ms);
  return 0;
}
