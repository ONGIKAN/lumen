const n=192, nn=n*n;
const a=new Float64Array(nn), b=new Float64Array(nn), c=new Float64Array(nn);
for(let i=0;i<nn;i++){ a[i]=(i*37)%1000; b[i]=(i*91)%1000; }
const t0=performance.now();
for(let r=0;r<n;r++)for(let col=0;col<n;col++){
  let acc=0; for(let k=0;k<n;k++) acc+=a[r*n+k]*b[k*n+col];
  c[r*n+col]=acc;
}
let tot=0; for(let i=0;i<nn;i++) tot+=c[i];
console.log(Math.trunc(tot), (performance.now()-t0).toFixed(2));
