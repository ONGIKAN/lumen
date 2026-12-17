#include <stdio.h>
int main(void) {
  long long s = 0;
  for (long long i = 1; i <= 20000000; i++) s += (i * 37) % 1000;
  printf("%lld\n", s);
  return 0;
}
