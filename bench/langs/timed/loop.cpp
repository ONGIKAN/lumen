#include <cstdio>
#include <cstdlib>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
int main(){double t0=now_ms();
char buf[64];
{const char* e = std::getenv("LMBENCH_M");
 long long m = (e && *e) ? std::atoll(e) : 1000;
 long long s = 0;
 for (long long i = 1; i <= 20000000; i++) s += (i * 37) % m;
 std::snprintf(buf, sizeof buf, "%lld", s);}
std::printf("%s %.3f\n", buf, now_ms()-t0);return 0;}
