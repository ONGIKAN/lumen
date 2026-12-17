#include <stdio.h>
#include <stdlib.h>
int main(void) {
  int n = 192;
  double* a = malloc(sizeof(double)*n*n);
  double* b = malloc(sizeof(double)*n*n);
  double* c = malloc(sizeof(double)*n*n);
  for (int i = 0; i < n*n; i++) { a[i] = (i*37)%1000; b[i] = (i*91)%1000; }
  for (int r = 0; r < n; r++)
    for (int col = 0; col < n; col++) {
      double acc = 0.0;
      for (int k = 0; k < n; k++) acc += a[r*n+k]*b[k*n+col];
      c[r*n+col] = acc;
    }
  double s = 0.0;
  for (int q = 0; q < n*n; q++) s += c[q];
  printf("n %d checksum %.14g\n", n, s);
  return 0;
}
