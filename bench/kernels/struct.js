const n=1000000;
const t0=performance.now();
const ps=new Array(n);
for(let i=0;i<n;i++) ps[i]={x:i,y:i*2};
let s=0; for(let i=0;i<n;i++) s+=ps[i].x+ps[i].y;
console.log(s, (performance.now()-t0).toFixed(2));
