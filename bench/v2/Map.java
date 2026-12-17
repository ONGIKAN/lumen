import java.util.*;
public class Map{ public static void main(String[] a){
  int n=1000000, ks=2000;
  long t0=System.nanoTime();
  HashMap<Integer,Long> m=new HashMap<>();
  for(int i=0;i<n;i++){ Integer k=i%ks; Long v=m.get(k); m.put(k, v==null?1L:v+1); }
  long s=0; for(int k=0;k<ks;k++){ Long v=m.get(k); if(v!=null) s+=v; }
  System.out.printf("%d %.2f%n", s, (System.nanoTime()-t0)/1e6);
}}
