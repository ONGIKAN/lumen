const t0=performance.now();
const n=1000000, ks=2000;
const m=new Map();
for(let i=0;i<n;i++){const k=i%ks; m.set(k,(m.get(k)||0)+1);}
let s=0; for(let k=0;k<ks;k++) s+=(m.get(k)||0);
console.log(s, (performance.now()-t0).toFixed(2));
