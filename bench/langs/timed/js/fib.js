"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
const t0 = performance.now();
let out;
{
    const r = fib(32);
    out = String(r);
}
console.log(`${out} ${(performance.now() - t0).toFixed(3)}`);
