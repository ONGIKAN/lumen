function qs(a,lo,hi){
  while(lo<hi){
    const p=a[(lo+hi)>>1]; let i=lo,j=hi;
    while(i<=j){ while(a[i]<p)i++; while(a[j]>p)j--;
      if(i<=j){const t=a[i];a[i]=a[j];a[j]=t;i++;j--;} }
    if(j-lo<hi-i){ if(lo<j)qs(a,lo,j); lo=i; } else { if(i<hi)qs(a,i,hi); hi=j; }
  }
}
const n=100000; let x=12345; const a=new Array(n);
for(let i=0;i<n;i++){ x=(Math.imul(x,1103515245)+12345)&0x7fffffff; a[i]=x%100000; }
const t0=performance.now();
qs(a,0,n-1);
let s=0; for(let i=0;i<n;i+=997) s+=a[i];
console.log(s, (performance.now()-t0).toFixed(2));
