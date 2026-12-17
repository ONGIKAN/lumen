#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
int main(void){double t0=now_ms();
char buf[64];{int n=2000000;long long*a=(long long*)malloc(sizeof(long long)*(size_t)n);for(int i=0;i<n;i++)a[i]=i%97;long long s=0;for(int i=0;i<n;i++)s+=a[i];snprintf(buf,sizeof buf,"%lld",s);free(a);}
printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
