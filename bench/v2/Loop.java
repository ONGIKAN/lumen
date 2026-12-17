class Loop{
  public static void main(String[] z){
    long m=1000; String e=System.getenv("LMBENCH_M"); if(e!=null&&!e.isEmpty()) m=Long.parseLong(e);
    long t0=System.nanoTime();
    long s=0;
    for(long i=1;i<=20000000L;i++) s+=(i*37)%m;
    System.out.printf("%d %.3f%n", s, (System.nanoTime()-t0)/1e6);
  }}
