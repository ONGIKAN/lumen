#include <cstdio>
#include <vector>
int main() {
  const int n = 2000000;
  std::vector<long long> a(n);
  for (int i = 0; i < n; i++) a[i] = i % 97;
  long long s = 0;
  for (int i = 0; i < n; i++) s += a[i];
  std::printf("%lld\n", s);
  return 0;
}
