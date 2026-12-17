public class Flt{ public static void main(String[] z){
  int n=10000000;
  long t0=System.nanoTime();
  double s=0; for(int i=0;i<n;i++) s+=1.0/(i+1);
  System.out.printf("%d %.2f%n",(long)(s*1e9),(System.nanoTime()-t0)/1e6);
}}
