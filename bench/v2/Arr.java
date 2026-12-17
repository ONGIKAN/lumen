class Arr{
  public static void main(String[] z){
    int n=2000000; long[] a=new long[n];
    long t0=System.nanoTime();
    for(int i=0;i<n;i++) a[i]=i%97;
    long s=0; for(int i=0;i<n;i++) s+=a[i];
    System.out.printf("%d %.3f%n", s, (System.nanoTime()-t0)/1e6);
  }}
