#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
int main(void){
  const int n=192; int nn=n*n;
  double*a=malloc(sizeof(double)*nn); double*b=malloc(sizeof(double)*nn); double*c=malloc(sizeof(double)*nn);
  for(int i=0;i<nn;i++){a[i]=(double)((i*37)%1000);b[i]=(double)((i*91)%1000);c[i]=0;}
  double t0=now_ms();
  for(int r=0;r<n;r++)for(int col=0;col<n;col++){
    double acc=0; for(int k=0;k<n;k++) acc+=a[r*n+k]*b[k*n+col];
    c[r*n+col]=acc;
  }
  double tot=0; for(int i=0;i<nn;i++) tot+=c[i];
  double ms=now_ms()-t0;
  printf("%lld %.2f\n",(long long)tot,ms);
  return 0;
}
