"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const t0 = performance.now();
let out;
{
    const n = 2000000;
    const a = new Float64Array(n);
    for (let i = 0; i < n; i++)
        a[i] = i % 97;
    let s = 0;
    for (let i = 0; i < n; i++)
        s += a[i];
    out = String(s);
}
console.log(`${out} ${(performance.now() - t0).toFixed(3)}`);
