// 校验 index.html 内联的兜底示例与 assets/wasm/examples.json 逐字段一致。
// 理由：examples.json 拉取失败时页面会用内联兜底；若两者不同步，线上就会出现「点开能看、跑起来输出对不上」的假象。
import fs from "node:fs";
import vm from "node:vm";

const html = fs.readFileSync("index.html", "utf8");
const m = html.match(/var PLAY_FALLBACK_EXAMPLES = (\[[\s\S]*?\n\]);/);
if (!m) { console.error("找不到 PLAY_FALLBACK_EXAMPLES 内联块"); process.exit(1); }

// 内联块是 JS 数组字面量（字符串里有转义），用 vm 直接求值，避免正则改写出错
let inlined;
try {
  inlined = vm.runInNewContext("(" + m[1] + ")");
} catch (e) {
  console.error("内联块无法求值:", e.message);
  process.exit(1);
}

const canon = JSON.parse(fs.readFileSync("assets/wasm/examples.json", "utf8"));
const key = (e) => [e.id, e.title, e.blurb, e.source].join("\u0000");

if (inlined.length !== canon.length) {
  console.error(`条数不一致：内联 ${inlined.length} 条，examples.json ${canon.length} 条`);
  process.exit(1);
}
let bad = 0;
for (let i = 0; i < canon.length; i++) {
  if (key(inlined[i]) !== key(canon[i])) {
    console.error(`第 ${i + 1} 条不一致：内联「${inlined[i].id}」vs examples.json「${canon[i].id}」`);
    bad++;
  }
}
if (bad) process.exit(1);
console.log(`兜底示例与 examples.json 逐字一致（${canon.length} 条）`);
