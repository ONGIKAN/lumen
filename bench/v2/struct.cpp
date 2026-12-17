#include <cstdio>
#include <vector>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
struct P{ long long x,y; };
int main(){
  const int n=1000000;
  double t0=now_ms();
  std::vector<P> ps; ps.reserve(n);
  for(int i=0;i<n;i++) ps.push_back(P{i,(long long)i*2});
  long long s=0; for(auto&p:ps) s+=p.x+p.y;
  std::printf("%lld %.3f\n", s, now_ms()-t0);
  return 0;
}
