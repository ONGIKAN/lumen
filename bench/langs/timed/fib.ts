export {};
function fib(n: number): number { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
const t0: number = performance.now();
let out: string;
{ const r: number = fib(32); out = String(r); }
console.log(`${out} ${(performance.now() - t0).toFixed(3)}`);
