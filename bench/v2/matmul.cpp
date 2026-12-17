#include <cstdio>
#include <vector>
#include <chrono>
static double now_ms(){using namespace std::chrono;return duration<double,std::milli>(steady_clock::now().time_since_epoch()).count();}
int main(){
  const int n=192, nn=n*n;
  std::vector<double> a(nn), b(nn), c(nn);
  for(int i=0;i<nn;i++){ a[i]=(double)((i*37)%1000); b[i]=(double)((i*91)%1000); }
  double t0=now_ms();
  for(int r=0;r<n;r++)for(int col=0;col<n;col++){
    double acc=0; for(int k=0;k<n;k++) acc+=a[r*n+k]*b[k*n+col];
    c[r*n+col]=acc; }
  double tot=0; for(double v: c) tot+=v;
  std::printf("%lld %.3f\n",(long long)tot, now_ms()-t0);
  return 0;
}
