#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
static long long fib(int n){return n<2?n:fib(n-1)+fib(n-2);}
int main(){double t0=now_ms();
char buf[64];{long long r=fib(32);std::snprintf(buf,sizeof buf,"%lld",r);}
std::printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
