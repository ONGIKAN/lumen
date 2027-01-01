// Lumen 浏览器侧 loader（ES module）。
//
// 用法：
//   import { createLumen } from "./lumen-loader.js";
//   const lumen = await createLumen();
//   const r = lumen.run('function main(): int\n  print("hi")\n  return 0\nend\n');
//   // r === { stdout: "hi\n", stderr: "", exit: 0 }
//
// 裸 C ABI（对应 lumen/src/web.rs）：
//   lumen_alloc(len)        分配源码缓冲
//   lumen_run(ptr, len)     执行源码，返回 JSON 结果字节长度
//   lumen_result_ptr()      取 JSON 结果指针
//   lumen_dealloc(ptr, len) 归还源码缓冲
//   lumen_version_ptr / lumen_version_len  版本号字符串

const DEFAULT_WASM_URL = new URL("./lumen-web.wasm", import.meta.url);

/**
 * 加载并实例化 Lumen wasm 模块。
 * @param {{ wasmUrl?: string|URL, wasmBuffer?: ArrayBuffer|Uint8Array }} [opts]
 *   - wasmUrl:  .wasm 地址（默认与本文件同目录的 lumen-web.wasm）
 *   - wasmBuffer: 直接给已下载的 wasm 字节（测试 / 打包场景用，优先于 wasmUrl）
 * @returns {Promise<{ run(source: string): {stdout:string, stderr:string, exit:number}, version: string }>}
 */
export async function createLumen(opts = {}) {
  let instance;

  if (opts.wasmBuffer) {
    // 直接给字节：跳过 fetch（node 测试 / 内嵌打包场景）。
    const { instance: inst } = await WebAssembly.instantiate(opts.wasmBuffer, {});
    instance = inst;
  } else {
    const wasmUrl = opts.wasmUrl || DEFAULT_WASM_URL;
    // 先走 instantiateStreaming；服务器 MIME 不是 application/wasm 时
    // （Pages / 静态目录不可假设 Content-Type），回退 fetch + instantiate。
    try {
      const resp = await fetch(wasmUrl);
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const { instance: inst } = await WebAssembly.instantiateStreaming(resp, {});
      instance = inst;
    } catch (_streamErr) {
      const resp = await fetch(wasmUrl);
      if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
      const buf = await resp.arrayBuffer();
      const { instance: inst } = await WebAssembly.instantiate(buf, {});
      instance = inst;
    }
  }

  const ex = instance.exports;
  const memory = ex.memory;
  const {
    lumen_alloc,
    lumen_dealloc,
    lumen_run,
    lumen_result_ptr,
    lumen_version_ptr,
    lumen_version_len,
  } = ex;

  function readCString(ptr, len) {
    const bytes = new Uint8Array(memory.buffer, ptr, len);
    return new TextDecoder("utf-8").decode(bytes);
  }

  /**
   * 跑一段 Lumen 源码。
   * @param {string} source
   * @returns {{ stdout: string, stderr: string, exit: number }}
   */
  function run(source) {
    const bytes = new TextEncoder().encode(source);
    const ptr = bytes.length === 0 ? 0 : lumen_alloc(bytes.length);
    if (bytes.length > 0) {
      new Uint8Array(memory.buffer, ptr, bytes.length).set(bytes);
    }
    const resultLen = lumen_run(ptr, bytes.length);
    const json = readCString(lumen_result_ptr(), resultLen);
    // 源码缓冲用完即归还（结果缓冲由 wasm 侧 thread-local 持有，下次 run 覆盖）。
    if (bytes.length > 0) lumen_dealloc(ptr, bytes.length);
    return JSON.parse(json);
  }

  const version = readCString(lumen_version_ptr(), lumen_version_len());

  return { run, version };
}
