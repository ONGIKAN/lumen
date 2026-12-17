class Sieve{
  public static void main(String[] z){
    int n=2000000; boolean[] mark=new boolean[n]; long cnt=0;
    long t0=System.nanoTime();
    for(int i=2;i<n;i++){ if(!mark[i]){ cnt++; for(long j=(long)i*i;j<n;j+=i) mark[(int)j]=true; } }
    System.out.printf("%d %.3f%n", cnt, (System.nanoTime()-t0)/1e6);
  }}
