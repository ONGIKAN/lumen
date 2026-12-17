public class Sort{
  static long[] a;
  static void qs(int lo,int hi){
    while(lo<hi){ long p=a[(lo+hi)>>1]; int i=lo,j=hi;
      while(i<=j){ while(a[i]<p)i++; while(a[j]>p)j--;
        if(i<=j){ long t=a[i];a[i]=a[j];a[j]=t;i++;j--; } }
      if(j-lo<hi-i){ if(lo<j)qs(lo,j); lo=i; } else { if(i<hi)qs(i,hi); hi=j; } }
  }
  public static void main(String[] z){
    int n=100000; long x=12345; a=new long[n];
    for(int i=0;i<n;i++){ x=(x*1103515245L+12345)&0x7fffffffL; a[i]=x%100000; }
    long t0=System.nanoTime();
    qs(0,n-1);
    long s=0; for(int i=0;i<n;i+=997) s+=a[i];
    System.out.printf("%d %.2f%n", s, (System.nanoTime()-t0)/1e6);
  }}
