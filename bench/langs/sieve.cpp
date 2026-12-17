#include <cstdio>
#include <cstring>
#include <cstdlib>
int main() {
  const int n = 2000000;
  char* mark = static_cast<char*>(std::malloc(n));
  std::memset(mark, 0, n);
  long long cnt = 0;
  for (int i = 2; i < n; i++) {
    if (!mark[i]) {
      cnt++;
      for (long long j = static_cast<long long>(i) * i; j < n; j += i) mark[j] = 1;
    }
  }
  std::printf("%lld\n", cnt);
  std::free(mark);
  return 0;
}
