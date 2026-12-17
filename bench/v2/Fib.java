class Fib{
  static long r;
  static long fib(int n){ return n<2?n:fib(n-1)+fib(n-2); }
  public static void main(String[] z){
    long t0=System.nanoTime();
    r=fib(32);
    System.out.printf("%d %.3f%n", r, (System.nanoTime()-t0)/1e6);
  }}
