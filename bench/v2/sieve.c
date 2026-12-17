#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
int main(void){double t0=now_ms();
char buf[64];{int n=2000000;char*mark=(char*)calloc((size_t)n,1);long long cnt=0;for(int i=2;i<n;i++){if(!mark[i]){cnt++;for(long long j=(long long)i*i;j<n;j+=i)mark[j]=1;}}snprintf(buf,sizeof buf,"%lld",cnt);free(mark);}
printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
