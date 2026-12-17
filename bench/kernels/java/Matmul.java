public class Matmul{ public static void main(String[] z){
  int n=192, nn=n*n;
  double[] a=new double[nn], b=new double[nn], c=new double[nn];
  for(int i=0;i<nn;i++){ a[i]=(i*37)%1000; b[i]=(i*91)%1000; }
  long t0=System.nanoTime();
  for(int r=0;r<n;r++) for(int col=0;col<n;col++){
    double acc=0; for(int k=0;k<n;k++) acc+=a[r*n+k]*b[k*n+col];
    c[r*n+col]=acc; }
  double tot=0; for(double v: c) tot+=v;
  System.out.printf("%d %.2f%n",(long)tot,(System.nanoTime()-t0)/1e6);
}}
