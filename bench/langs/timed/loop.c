#include <stdio.h>
#include <stdlib.h>
#include <time.h>
static double now_ms(void){struct timespec t;clock_gettime(CLOCK_MONOTONIC,&t);return t.tv_sec*1000.0+t.tv_nsec/1e6;}
int main(void){double t0=now_ms();
char buf[64];
{const char* e = getenv("LMBENCH_M");
 long long m = (e && *e) ? atoll(e) : 1000;
 long long s = 0;
 for (long long i = 1; i <= 20000000; i++) s += (i * 37) % m;
 snprintf(buf, sizeof buf, "%lld", s);}
printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
