export {};
const t0: number = performance.now();
let out: string;
{ const n: number = 2000000; const mark: Uint8Array = new Uint8Array(n); let cnt: number = 0; for (let i: number = 2; i < n; i++) { if (mark[i] === 0) { cnt++; for (let j: number = i * i; j < n; j += i) mark[j] = 1; } } out = String(cnt); }
console.log(`${out} ${(performance.now() - t0).toFixed(3)}`);
