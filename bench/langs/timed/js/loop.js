"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const t0 = performance.now();
const m = Number(process.env.LMBENCH_M || 1000);
let s = 0;
for (let i = 1; i <= 20000000; i++)
    s += (i * 37) % m;
console.log(`${s} ${(performance.now() - t0).toFixed(3)}`);
