#include <cstdio>
#include <unordered_map>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
int main(){
  const int n=1000000, ks=2000;
  double t0=now_ms();
  std::unordered_map<long long,long long> m;
  m.reserve(4096);
  for(int i=0;i<n;i++){ long long k=i%ks; m[k]++; }
  long long s=0; for(int k=0;k<ks;k++) s+=m[(long long)k];
  std::printf("%lld %.3f\n", s, now_ms()-t0);
  return 0;
}
