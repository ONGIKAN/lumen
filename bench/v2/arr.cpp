#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
int main(){double t0=now_ms();
char buf[64];{int n=2000000;std::vector<long long>a(n);for(int i=0;i<n;i++)a[i]=i%97;long long s=0;for(int i=0;i<n;i++)s+=a[i];std::snprintf(buf,sizeof buf,"%lld",s);}
std::printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
