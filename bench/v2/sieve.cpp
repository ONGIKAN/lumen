#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
int main(){double t0=now_ms();
char buf[64];{int n=2000000;std::vector<char>mark(n,0);long long cnt=0;for(int i=2;i<n;i++){if(!mark[i]){cnt++;for(long long j=(long long)i*i;j<n;j+=i)mark[j]=1;}}std::snprintf(buf,sizeof buf,"%lld",cnt);}
std::printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
