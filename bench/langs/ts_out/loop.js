"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
let s = 0;
for (let i = 1; i <= 20000000; i++)
    s += (i * 37) % 1000;
console.log(s);
