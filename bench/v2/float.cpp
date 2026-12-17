#include <cstdio>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
int main(){
  const int n=10000000;
  double t0=now_ms();
  double s=0.0;
  for(int i=0;i<n;i++) s+=1.0/(double)(i+1);
  std::printf("%lld %.3f\n",(long long)(s*1e9), now_ms()-t0);
  return 0;
}
