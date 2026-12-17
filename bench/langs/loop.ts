export {};
let s: number = 0;
for (let i: number = 1; i <= 20000000; i++) s += (i * 37) % 1000;
console.log(s);
