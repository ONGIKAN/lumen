#!/usr/bin/env node
// wasm 解释档离线冒烟：不经浏览器，直接用 node 实例化 assets/wasm/lumen-web.wasm，
// 把 web/examples/ 里的内置示例跑一遍，与 web/examples/expected.json 逐字节比对。
//
// 这条闸门的作用：CI 上不装浏览器也能挡住「wasm 产物与示例输出脱节」的回归
// （浏览器侧逐字节验收见 scripts/wasm-browser-check.sh）。
//
// 用法：node scripts/wasm-smoke.mjs [--root <仓库根>]
// 退出码：0 全过；1 有差异；2 环境/产物缺失。

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
let root = path.resolve(here, "..");
for (let i = 2; i < process.argv.length; i++) {
  if (process.argv[i] === "--root" && process.argv[i + 1]) root = path.resolve(process.argv[++i]);
}

const wasmPath = path.join(root, "assets/wasm/lumen-web.wasm");
const loaderPath = path.join(root, "assets/wasm/lumen-loader.js");
const expectedPath = path.join(root, "web/examples/expected.json");
const examplesPath = path.join(root, "assets/wasm/examples.json");

for (const f of [wasmPath, loaderPath, expectedPath, examplesPath]) {
  if (!fs.existsSync(f)) {
    console.error(`wasm-smoke: 缺少 ${path.relative(root, f)}`);
    process.exit(2);
  }
}

const { createLumen } = await import(loaderPath);
const lumen = await createLumen({ wasmBuffer: fs.readFileSync(wasmPath) });
const examples = JSON.parse(fs.readFileSync(examplesPath, "utf8"));
const expected = JSON.parse(fs.readFileSync(expectedPath, "utf8"));

let bad = 0;
console.log(`wasm-smoke: 产物 ${fs.statSync(wasmPath).size} 字节，示例 ${examples.length} 条，version=${lumen.version}`);

for (const ex of examples) {
  let res;
  try {
    res = lumen.run(ex.source);
  } catch (err) {
    console.error(`  ✗ ${ex.id}: 运行抛错 ${err.message}`);
    bad++;
    continue;
  }
  const want = expected[ex.id];
  if (want === undefined) {
    console.error(`  ✗ ${ex.id}: expected.json 缺少该示例的期望输出`);
    bad++;
  } else if (res.stdout !== want) {
    console.error(`  ✗ ${ex.id}: stdout 不一致（得到 ${res.stdout.length}B，期望 ${want.length}B）`);
    bad++;
  } else if (res.exit !== 0 || res.stderr !== "") {
    console.error(`  ✗ ${ex.id}: exit=${res.exit} stderr=${JSON.stringify(res.stderr.slice(0, 120))}`);
    bad++;
  } else {
    console.log(`  ✓ ${ex.id}: ${want.length}B 逐字节一致，exit 0`);
  }
}

// 报错路径也要验：坏语法必须给非零退出码 + 非空 stderr（不许静默）
const broken = lumen.run("function main( end\n");
if (broken.exit === 0 || !broken.stderr.includes("error[")) {
  console.error(`  ✗ 语法错路径: exit=${broken.exit} stderr=${JSON.stringify(broken.stderr.slice(0, 120))}`);
  bad++;
} else {
  console.log(`  ✓ 语法错路径: exit=${broken.exit}，stderr 含 error[`);
}

// 宿主能力必须明确报「浏览器内不可用」，不许静默返回空值 / 落成 wasm 陷阱
for (const [label, src, tag] of [
  ["fs", 'function main(): int\n  print(read_file("/etc/passwd"));\n  return 0\nend', "（fs）"],
  ["time", "function main(): int\n  print(time_ms());\n  return 0\nend", "（time）"],
  ["net", 'function main(): int\n  print(net_connect("127.0.0.1", 80));\n  return 0\nend', "（net）"],
  ["gui", 'function main(): int\n  print(gui_open(640, 480, "t"));\n  return 0\nend', "（gui）"],
  ["process", 'function main(): int\n  print(env("PATH"));\n  return 0\nend', "（process）"],
  // extern 里的宿主时钟：桩恒返回 0 比报错更危险（差值计时会永远为 0）
  ["extern clock", "extern fn clock(): int\n\nfunction main(): int\n  print(clock());\n  return 0\nend", "（time）"],
]) {
  const r = lumen.run(src);
  if (r.exit === 0 || !r.stderr.includes(tag)) {
    console.error(`  ✗ ${label} 桩: exit=${r.exit} stderr=${JSON.stringify(r.stderr.slice(0, 120))}`);
    bad++;
  } else {
    console.log(`  ✓ ${label} 桩: 明确报「浏览器内不可用${tag}」`);
  }
}

if (bad > 0) {
  console.error(`wasm-smoke: ${bad} 项不通过`);
  process.exit(1);
}
console.log("wasm-smoke: 全部通过");
