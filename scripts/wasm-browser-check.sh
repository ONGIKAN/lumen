#!/usr/bin/env bash
# Lumen 官网「在线试用」无头浏览器验收脚本（Wave-21 P3，目标 v0.24.0）
#
# 一条命令跑完；非零退出即验收失败。断言面：
#   1. 页面加载 → 等 wasm/loader 就绪 → 依次点每个示例 chip → 点运行 →
#      抓输出区文本，与 web/examples/expected.json 逐字节一致（diff 为空才算过）；
#   2. 改代码再运行（编辑器追加一句 print("在线试改");）→ 输出必须出现新句子
#      （证明真编译执行，不是回放预置结果）；
#   3. 故意写坏语法（function main( end）→ stderr 必须出现 `error[` 且非空、exit 非 0；
#   4. 取证：页面确实 fetch 了 assets/wasm/lumen-web.wasm（用 Resource Timing API
#      performance.getEntriesByType('resource') 断言，不依赖 net-log）；
#   5. 截图存 dev/artifacts/2027-01-01-wasm/：桌面 1440×900、移动 390×844、报错态。
#
# 用法：
#   scripts/wasm-browser-check.sh [--root <仓库根>] [--harness] [--url <页面对应的基址>] [--keep]
#     --root DIR    工作树根目录（默认脚本所在目录的上一级）
#     --harness     跑 .work/w21p3/harness 桩页面（合并前打通 CDP 通路用；桩模式不做 wasm 逐字节比对）
#     --url URL     直接对一个已起好的基址跑（跳过本机 http.server）；URL 以 / 结尾
#     --keep        跑完保留临时 profile / 截图（默认清理 profile）
#
# 退出码：0 全部通过；1 断言失败；2 环境硬错误 / 产物未就位（页面未合并、wasm 缺失等）。
#
# DOM 契约（与 P1/P2 合并后的真实 #play 块对齐；若最终选择器不同，改下方 SELECTORS 段即可）：
#   #play                         试用区容器；缺失即判定「页面未合并」
#   button.play-chip[data-example-id]  示例 chip（examples.json 里的 id）
#   textarea#playSource           编辑器源码区
#   button#playRun                运行按钮
#   pre#playStdout                stdout 输出区
#   pre#playStderr                stderr 输出区
#   window.lumenWasmReady === true  loader/wasm 就绪标志
#   window.lumenLastRun = {stdout, stderr, exit}  最近一次运行结果（页面写回）
#
# 依赖：本机 chromium（/usr/local/bin/chromium 或 PATH 上的 chromium）、node v22（自带全局 WebSocket）、
# python3（起静态文件服务）。不引入任何需要联网安装的 npm 依赖。
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODE="real"
BASE_URL_OVERRIDE=""
KEEP=0

while [ $# -gt 0 ]; do
  case "$1" in
    --root)   ROOT="$2"; shift 2 ;;
    --harness) MODE="harness"; shift ;;
    --url)    BASE_URL_OVERRIDE="$2"; shift 2 ;;
    --keep)   KEEP=1; shift ;;
    *) echo "wasm-browser-check: 未知参数 $1" >&2; exit 2 ;;
  esac
done

cd "$ROOT" || { echo "wasm-browser-check: 进不去 ROOT=$ROOT" >&2; exit 2; }

# ---------- 前置：工具与交付文件就位 ----------
need_bin() { command -v "$1" >/dev/null 2>&1 || { echo "wasm-browser-check: 缺少 $1" >&2; exit 2; }; }
need_bin node
need_bin python3
CHROMIUM="$(command -v chromium || command -v chromium-browser || true)"
[ -n "$CHROMIUM" ] || { echo "wasm-browser-check: 找不到 chromium" >&2; exit 2; }

for f in web/examples/expected.json assets/wasm/examples.json; do
  [ -f "$ROOT/$f" ] || { echo "wasm-browser-check: 缺少交付文件 $ROOT/$f" >&2; exit 2; }
done
shopt -s nullglob
lm_files=("$ROOT"/web/examples/*.lm)
[ ${#lm_files[@]} -gt 0 ] || { echo "wasm-browser-check: web/examples/ 下没有 .lm 示例" >&2; exit 2; }

WASM_NAME="lumen-web.wasm"
WASM_PATH="assets/wasm/$WASM_NAME"
ART_DIR="$ROOT/dev/artifacts/2027-01-01-wasm"
mkdir -p "$ART_DIR"

# 真实模式下本机 wasm 产物必须就位（--url 指向外部已部署页面时除外，那时以页面 resource 取证为准）；
# 未就位属于「等合并后复跑」，不算断言失败。
if [ "$MODE" = "real" ] && [ -z "$BASE_URL_OVERRIDE" ] && [ ! -f "$ROOT/$WASM_PATH" ]; then
  echo "wasm-browser-check: 未找到 $ROOT/$WASM_PATH（P1/P2 wasm 产物尚未合并）。" >&2
  echo "wasm-browser-check: 浏览器通路未验证，等合并后复跑；脚本与示例已就位。" >&2
  exit 2
fi

# ---------- 起静态服务（除非 --url 给了外部基址） ----------
SERVER_PID=""
CHROME_PID=""
PROFILE_DIR=""
cleanup() {
  [ -n "$SERVER_PID" ] && kill "$SERVER_PID" 2>/dev/null || true
  [ -n "$CHROME_PID" ] && kill "$CHROME_PID" 2>/dev/null || true
  if [ "$KEEP" -eq 0 ] && [ -n "$PROFILE_DIR" ]; then rm -rf "$PROFILE_DIR" 2>/dev/null || true; fi
}
trap cleanup EXIT

if [ -z "$BASE_URL_OVERRIDE" ]; then
  SRV_PORT="$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1]);s.close()')"
  python3 -m http.server "$SRV_PORT" --bind 127.0.0.1 --directory "$ROOT" >/tmp/w21p3-http.log 2>&1 &
  SERVER_PID=$!
  BASE_URL="http://127.0.0.1:$SRV_PORT/"
  # 等服务起来
  for _ in 1 2 3 4 5 6 7 8; do
    curl -sf -o /dev/null "$BASE_URL" && break
    sleep 0.5
  done
else
  BASE_URL="$BASE_URL_OVERRIDE"
fi

PAGE_PATH="index.html"
[ "$MODE" = "harness" ] && PAGE_PATH="harness/index.html"

CDP_PORT="$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1]);s.close()')"
PROFILE_DIR="$(mktemp -d /tmp/w21p3-chrome-prof.XXXXXX)"

"$CHROMIUM" \
  --headless=new --disable-gpu --no-sandbox --disable-dev-shm-usage \
  --disable-features=SharedMemoryFile \
  --remote-debugging-port="$CDP_PORT" \
  --user-data-dir="$PROFILE_DIR" \
  --window-size=1440,900 \
  about:blank >/tmp/w21p3-chrome.log 2>&1 &
CHROME_PID=$!

# 等 CDP 端点
for _ in 1 2 3 4 5 6 7 8 9 10; do
  curl -sf "http://127.0.0.1:$CDP_PORT/json/list" >/dev/null 2>&1 && break
  sleep 0.5
done

NODE_CLIENT="$(mktemp /tmp/w21p3-cdp-check.XXXXXX.mjs)"
cat > "$NODE_CLIENT" <<'NODE_EOF'
#!/usr/bin/env node
// Wave-21 P3 无头浏览器验收 CDP 客户端（由 wasm-browser-check.sh 生成到临时目录，不入库）。
// 入参（argv）：ROOT BASE_URL PAGE_PATH MODE ART_DIR CDP_PORT
import fs from "node:fs";

const [ROOT, BASE_URL, PAGE_PATH, MODE, ART_DIR, CDP_PORT] = process.argv.slice(2);
const HARNESS = MODE === "harness";
const WASM_NAME = "lumen-web.wasm";

const examples = JSON.parse(fs.readFileSync(`${ROOT}/assets/wasm/examples.json`, "utf-8"));
const expected = JSON.parse(fs.readFileSync(`${ROOT}/web/examples/expected.json`, "utf-8"));

let fail = 0;
const report = [];
function log(line) { console.log(line); }
function failAssert(name, detail) {
  fail = 1;
  report.push({ name, ok: false, detail });
  log(`  ✗ ${name}: ${detail}`);
}
function passAssert(name, detail) {
  report.push({ name, ok: true, detail });
  log(`  ✓ ${name}: ${detail}`);
}

// ---------- CDP 连接 ----------
const targets = await (await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`)).json();
const page = targets.find((t) => t.type === "page") || targets[0];
if (!page || !page.webSocketDebuggerUrl) {
  console.error("找不到 CDP page target"); process.exit(2);
}
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((res, rej) => { ws.onopen = res; ws.onerror = rej; });

let msgId = 0;
const pending = new Map();
ws.onmessage = (ev) => {
  const m = JSON.parse(ev.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m.result); pending.delete(m.id); }
};
function send(method, params = {}) {
  const id = ++msgId;
  return new Promise((res) => { pending.set(id, res); ws.send(JSON.stringify({ id, method, params })); });
}
async function evalExpr(expr, awaitPromise = false) {
  const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise });
  if (r.exceptionDetails) return { __error: r.exceptionDetails.text || JSON.stringify(r.exceptionDetails) };
  return r.result && r.result.value;
}
function sleep(ms) { return new Promise((r) => setTimeout(r, ms)); }

await send("Page.enable");
await send("Runtime.enable");
await send("Network.enable");

// ---------- 导航 ----------
const navUrl = new URL(PAGE_PATH, BASE_URL).href;
log(`导航: ${navUrl}（mode=${MODE}）`);
await send("Page.navigate", { url: navUrl });
await new Promise((res) => {
  const t = setTimeout(res, 8000);
  // loadEventFired 事件在本客户端未挂监听，这里兜底轮询 ready 标志
});

async function waitReady(label) {
  for (let i = 0; i < 60; i++) {
    if ((await evalExpr("window.lumenWasmReady === true")) === true) return true;
    await sleep(500);
  }
  return false;
}

// 等就绪标志
let ready = false;
for (let i = 0; i < 60; i++) {
  const v = await evalExpr("window.lumenWasmReady === true");
  if (v === true) { ready = true; break; }
  await sleep(500);
}
if (!ready) { failAssert("wasm/loader 就绪", "30s 内 window.lumenWasmReady 未置 true"); process.exit(1); }
passAssert("wasm/loader 就绪", "window.lumenWasmReady === true");

// #play 容器存在
const hasPlay = await evalExpr("!!document.getElementById('play')");
if (!hasPlay) { failAssert("#play 容器", "页面上找不到 #play（P1/P2 试用块未合并）"); process.exit(1); }
passAssert("#play 容器", "存在");

// ---------- 取证 4：wasm 资源请求 ----------
if (HARNESS) {
  log("  · 桩模式：跳过 wasm 资源请求取证（桩不加载真实 wasm）");
} else {
  const wasmEntries = await evalExpr(`JSON.stringify(performance.getEntriesByType('resource')
    .map(e => ({ name: e.name, initiator: e.initiatorType, size: e.transferSize, body: e.decodedBodySize }))
    .filter(e => e.name.endsWith('${WASM_NAME}')))`);
  const wasmList = JSON.parse(wasmEntries || "[]");
  if (wasmList.length === 0) {
    failAssert("wasm 资源请求", `performance resource 中没有 ${WASM_NAME}`);
  } else {
    const e = wasmList[0];
    log(`  · wasm 资源: ${e.name}（initiator=${e.initiator}, transferSize=${e.size}, decodedBody=${e.body}）`);
    passAssert("wasm 资源请求", `已 fetch ${WASM_NAME}`);
  }
}

// chip 数量与 examples.json 对齐
const chipCount = await evalExpr("document.querySelectorAll('.play-chip[data-example-id]').length");
if (chipCount !== examples.length) {
  failAssert("示例 chip 数量", `页面 ${chipCount} ≈ examples.json ${examples.length}`);
} else {
  passAssert("示例 chip 数量", `${examples.length} 个`);
}

async function clickChip(id) {
  await evalExpr(`document.querySelector('.play-chip[data-example-id="${id}"]')?.click()`);
}
async function clickRun() {
  await evalExpr("document.getElementById('playRun')?.click()");
}
async function readEditor() {
  return await evalExpr("document.getElementById('playSource')?.value ?? ''");
}
async function setEditor(src) {
  // 用 JSON 注入源码，避免引号转义问题
  await evalExpr(`(() => { const t = document.getElementById('playSource'); t.value = ${JSON.stringify(src)}; })()`);
}
async function waitRunSettle() {
  for (let i = 0; i < 40; i++) {
    const r = await evalExpr("JSON.stringify(window.lumenLastRun || {stdout:'',stderr:'',exit:null})");
    const last = JSON.parse(r);
    if (last.exit !== null && last.exit !== undefined) {
      const a = last.stdout;
      await sleep(150);
      const r2 = await evalExpr("JSON.stringify(window.lumenLastRun || {stdout:'',stderr:'',exit:null})");
      if (JSON.parse(r2).stdout === a) return last;
    }
    await sleep(250);
  }
  const r = await evalExpr("JSON.stringify(window.lumenLastRun || {stdout:'',stderr:'',exit:null})");
  return JSON.parse(r);
}

// ---------- 断言 1：逐示例比对 ----------
let firstShot = null;
for (const ex of examples) {
  await clickChip(ex.id);
  await sleep(120);
  const editorSrc = await readEditor();
  if (!HARNESS && editorSrc !== ex.source) {
    failAssert(`chip ${ex.id} 载入源码`, "编辑器内容与 examples.json.source 不一致");
    continue;
  }
  await clickRun();
  const last = await waitRunSettle();

  if (HARNESS) {
    if (!editorSrc || editorSrc.length === 0) {
      failAssert(`chip ${ex.id} 载入源码`, "编辑器为空");
    } else if (!last.stdout) {
      failAssert(`chip ${ex.id} 运行写回`, "stdout 区域为空");
    } else {
      passAssert(`chip ${ex.id}（桩通路）`, `editor=${editorSrc.length}B, stdout=${last.stdout.length}B`);
    }
  } else {
    const want = expected[ex.id] ?? "";
    if (last.stdout !== want) {
      const a = last.stdout.split("\n").length, b = want.split("\n").length;
      failAssert(`示例 ${ex.id} 输出逐字节一致`, `stdout ${last.stdout.length}B/${a} 行 ≠ 期望 ${want.length}B/${b} 行`);
    } else if (last.exit !== 0) {
      failAssert(`示例 ${ex.id} 退出码`, `exit=${last.exit}`);
    } else {
      passAssert(`示例 ${ex.id} 输出逐字节一致`, `${want.length}B 与 expected.json 完全一致`);
    }
  }
  if (!firstShot) firstShot = ex.id;
}

// ---------- 断言 2：改代码再运行，新句子必须出现 ----------
if (!HARNESS) {
  const cur = await readEditor();
  // 在最后一个 return 之前插一句 print（保证新句子落在函数体内，且不破坏后续的收尾语句）
  const at = cur.lastIndexOf("return");
  const edited = at >= 0
    ? cur.slice(0, at) + 'print("在线试改");\n  ' + cur.slice(at)
    : cur + '\nprint("在线试改");\n';
  await setEditor(edited);
  await clickRun();
  const last = await waitRunSettle();
  if (last.stdout.includes("在线试改")) {
    passAssert("改代码再运行", "输出区出现新句子「在线试改」，证明真编译执行");
  } else {
    failAssert("改代码再运行", "输出区未出现「在线试改」（可能是回放预置结果）");
  }

  // ---------- 断言 3：语法报错不被吞 ----------
  await setEditor("function main( end\n");
  await clickRun();
  const bad = await waitRunSettle();
  const stderr = bad.stderr || "";
  if (stderr.includes("error[") && stderr.trim().length > 0 && bad.exit !== 0) {
    passAssert("语法错误报错", `stderr 含 error[ 且 exit=${bad.exit}`);
  } else {
    failAssert("语法错误报错", `stderr=${JSON.stringify(stderr.slice(0,120))} exit=${bad.exit}`);
  }
} else {
  log("  · 桩模式：跳过「改代码再运行」与「语法报错」断言（桩不编译执行）");
}

// ---------- 断言 5：截图 ----------
// 换视口（桌面 ↔ 移动）后必须 reload：CDP 的 Emulation.setDeviceMetricsOverride 在中途改值不会重新排版，
// 页面会继续按旧视口渲染，截出来就像「内容只占左边半屏」。每次截图都重新加载一遍，视口才是真的。
async function shot(name, w, h, mobile, prepare) {
  // 注意 mobile 标志固定 false：mobile:true 会让 Chrome 对超宽内容做 shrink-to-fit（整页缩到 0.46 倍），
  // 截图会变成「内容只占左边半屏」的假象——那是模拟器行为，真机在 width=device-width 下是横向溢出可滑动。
  // 这里用「窄视口 + dsf 2」表达移动端：媒体查询按 CSS 宽度生效，布局与真机一致。
  await send("Emulation.setDeviceMetricsOverride", {
    width: w, height: h, deviceScaleFactor: mobile ? 2 : 1, mobile: false,
  });
  await send("Page.reload", { ignoreCache: true });
  if (!(await waitReady(name))) {
    failAssert(`截图就绪: ${name}`, "重新加载后 30s 内 lumenWasmReady 未置 true");
    return;
  }
  if (prepare) await prepare();
  await sleep(250);
  // 把试用区滚到视口顶部下方 ~96px：同时看得见标题、示例 chip、编辑器、输出区与运行按钮。
  // 注意 html 带 scroll-behavior:smooth，`scrollIntoView` 在无头模式下可能只排队不生效，
  // 这里强制 auto 后直接 scrollTo 并回读 scrollY 确认。
  // 卡片能整块放下（视口高 - 96 - 32 的余量）就顶部对齐；放不下就对齐到卡片底部，保证运行按钮可见。
  const scrolled = await evalExpr(`(() => {
    const el = document.querySelector('.play-card');
    if (!el) return -1;
    document.documentElement.style.scrollBehavior = 'auto';
    const r = el.getBoundingClientRect();
    const fits = r.height <= window.innerHeight - 128;
    const want = fits
      ? window.scrollY + r.top - 96
      : window.scrollY + r.bottom - (window.innerHeight - 32);
    window.scrollTo(0, Math.max(0, want));
    return Math.round(window.scrollY);
  })()`);
  await sleep(400);
  if (typeof scrolled !== "number" || scrolled <= 0) log(`  ! 滚动到试用区失败（scrollY=${scrolled}）`);
  // 直接截视口：clip 是文档坐标，浏览器只画视口附近，离屏区域会拍成纯白。
  const r = await send("Page.captureScreenshot", { format: "png" });
  fs.writeFileSync(`${ART_DIR}/${name}`, Buffer.from(r.data, "base64"));
  log(`  · 截图: ${ART_DIR}/${name}（${w}×${h}）`);
}

const firstExampleId = examples.length ? examples[0].id : null;
const runFirst = async () => {
  if (!firstExampleId) return;
  await clickChip(firstExampleId);
  await sleep(120);
  await clickRun();
  await waitRunSettle();
};

// 三张截图：桌面 / 移动 / 报错态。每张都先 reload 保证视口生效。
await shot(`desktop-1440x900-${MODE}.png`, 1440, 900, false, runFirst);
await shot(`mobile-390x844-${MODE}.png`, 390, 844, true, runFirst);
await shot(`error-state-${MODE}.png`, 1440, 900, false, async () => {
  await setEditor("function main( end\n");
  await clickRun();
  await waitRunSettle();
});

log(`\n汇总: ${report.filter(r => r.ok).length}/${report.length} 通过（mode=${MODE}）`);
process.exit(fail);
NODE_EOF

node "$NODE_CLIENT" "$ROOT" "$BASE_URL" "$PAGE_PATH" "$MODE" "$ART_DIR" "$CDP_PORT"
RC=$?
rm -f "$NODE_CLIENT"
exit "$RC"
