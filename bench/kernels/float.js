const n=10000000;
const t0=performance.now();
let s=0; for(let i=0;i<n;i++) s+=1/(i+1);
console.log(Math.trunc(s*1e9), (performance.now()-t0).toFixed(2));
