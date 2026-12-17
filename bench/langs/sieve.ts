export {};
const n: number = 2000000;
const mark: Uint8Array = new Uint8Array(n);
let cnt: number = 0;
for (let i: number = 2; i < n; i++) {
  if (mark[i] === 0) {
    cnt++;
    for (let j: number = i * i; j < n; j += i) mark[j] = 1;
  }
}
console.log(cnt);
