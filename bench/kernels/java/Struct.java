public class Struct{
  static final class P{ final long x,y; P(long x,long y){this.x=x;this.y=y;} }
  public static void main(String[] z){
    int n=1000000;
    long t0=System.nanoTime();
    P[] ps=new P[n];
    for(int i=0;i<n;i++) ps[i]=new P(i,i*2L);
    long s=0; for(int i=0;i<n;i++) s+=ps[i].x+ps[i].y;
    System.out.printf("%d %.2f%n",s,(System.nanoTime()-t0)/1e6);
  }}
