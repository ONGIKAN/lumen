"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const n = 2000000;
const mark = new Uint8Array(n);
let cnt = 0;
for (let i = 2; i < n; i++) {
    if (mark[i] === 0) {
        cnt++;
        for (let j = i * i; j < n; j += i)
            mark[j] = 1;
    }
}
console.log(cnt);
