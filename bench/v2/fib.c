#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
static long long fib(int n){return n<2?n:fib(n-1)+fib(n-2);}
int main(void){double t0=now_ms();
char buf[64];{long long r=fib(32);snprintf(buf,sizeof buf,"%lld",r);}
printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
