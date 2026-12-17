export {};
const n: number = 2000000;
const a: Float64Array = new Float64Array(n);
for (let i: number = 0; i < n; i++) a[i] = i % 97;
let s: number = 0;
for (let i: number = 0; i < n; i++) s += a[i];
console.log(s);
