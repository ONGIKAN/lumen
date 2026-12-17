export {};
const t0: number = performance.now();
declare const process: { env: { [k: string]: string | undefined } };
const m: number = Number(process.env.LMBENCH_M || 1000);
let s: number = 0;
for (let i: number = 1; i <= 20000000; i++) s += (i * 37) % m;
console.log(`${s} ${(performance.now() - t0).toFixed(3)}`);
