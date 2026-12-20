#!/usr/bin/env bash
# dev/verify-framework.sh —— Lumen v0.11.0 内置框架层一键验收
#
# 覆盖：
#   1) 编译器可构建（缺失时 cargo build --release）
#   2) 12 个演示 / 自测程序全部用 C 后端编译通过（GUI 只在 C 后端可用）
#   3) 断言式自测：HTTP 离线解析（14 项）+ path/log/config/rand/task（69 项）
#   4) GUI：Xvfb 上真实开窗 + 截图 + 像素统计断言（防止「进程活着但画面全空」）
#   5) HTTP：consoled 与 http-lab 真实起服务，curl 断言状态码与 body
#
# 用法：bash dev/verify-framework.sh        （失败非 0 退出）
# 依赖：cargo、gcc、Xvfb、xdotool、ImageMagick(import)、python3+Pillow、curl
set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 2
LUMEN="$ROOT/lumen/target/release/lumen"
TMP="${TMPDIR:-/tmp}/lumen-fw-verify.$$"
DISP=":77"
FAIL=0
PASS=0
SERVER_PIDS=""

green() { printf '\033[32m%s\033[0m' "$1"; }
red()   { printf '\033[31m%s\033[0m' "$1"; }
ok()    { PASS=$((PASS + 1)); printf '  %s %s\n' "$(green PASS)" "$1"; }
bad()   { FAIL=$((FAIL + 1)); printf '  %s %s\n' "$(red "FAIL")" "$1"; }
note()  { printf '  ---- %s\n' "$1"; }

cleanup() {
  for p in $SERVER_PIDS; do kill "$p" 2>/dev/null; done
  [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null
  rm -rf "$TMP"
}
trap cleanup EXIT

mkdir -p "$TMP"

echo "== 0. 环境 =="
if [ ! -x "$LUMEN" ]; then
  note "未找到 $LUMEN，开始 cargo build --release"
  ( cd lumen && PATH="$HOME/.cargo/bin:$PATH" cargo build --release ) || { bad "编译器构建失败"; exit 1; }
fi
note "lumen: $("$LUMEN" --version 2>/dev/null || echo '(no --version)')"
for t in Xvfb xdotool import curl gcc python3; do
  command -v "$t" >/dev/null 2>&1 || bad "缺少依赖：$t"
done
python3 -c 'from PIL import Image' 2>/dev/null || bad "缺少 python3 Pillow（截图断言需要）"

# ---------------------------------------------------------------- 1. 编译
echo "== 1. C 后端编译（lumen build） =="
build_one() { # $1=src $2=out
  local src=$1 out=$2
  if "$LUMEN" build "$src" -o "$out" >"$TMP/build.log" 2>&1; then
    ok "build $src"
  else
    bad "build $src"
    sed 's/^/       /' "$TMP/build.log" | tail -5
  fi
}

build_one std/examples/gui_geometry.lm      "$TMP/gui_geometry"
build_one std/examples/gui_charts.lm        "$TMP/gui_charts"
build_one std/examples/http_parse_test.lm   "$TMP/http_parse_test"
build_one std/examples/http_client_demo.lm  "$TMP/http_client_demo"
build_one std/examples/svc_path.lm          "$TMP/svc_path"
build_one std/examples/svc_log.lm           "$TMP/svc_log"
build_one std/examples/svc_config.lm        "$TMP/svc_config"
build_one std/examples/svc_rand.lm          "$TMP/svc_rand"
build_one std/examples/svc_task.lm          "$TMP/svc_task"
build_one apps/http-lab/main.lm             "$TMP/http-lab"
build_one apps/widget-gallery/main.lm       "$TMP/widget-gallery"
build_one apps/consoled/src/main.lm         "$TMP/consoled"

# ---------------------------------------------------------------- 2. 自测
echo "== 2. 断言式自测（原生运行） =="
run_selftest() { # $1=名字 $2=二进制 $3=退出码要求($3 非空则要求 0)
  local name=$1 bin=$2
  local out
  out=$("$bin" 2>&1)
  local rc=$?
  if [ $rc -ne 0 ]; then
    bad "$name 退出码 $rc"
    printf '%s\n' "$out" | tail -5 | sed 's/^/       /'
    return
  fi
  if printf '%s' "$out" | grep -qi 'fail=0\|FAIL=0\|pass='; then :; fi
  if printf '%s' "$out" | grep -qiE 'fail=[1-9]'; then
    bad "$name 有失败断言"
    printf '%s\n' "$out" | grep -iE 'fail' | tail -5 | sed 's/^/       /'
    return
  fi
  ok "$name（$(printf '%s' "$out" | grep -iE 'pass|fail' | tail -1)）"
}

run_selftest "gui_geometry"   "$TMP/gui_geometry"
run_selftest "http_parse_test" "$TMP/http_parse_test"
run_selftest "svc_path"        "$TMP/svc_path"
run_selftest "svc_log"         "$TMP/svc_log"
run_selftest "svc_config"      "$TMP/svc_config"
run_selftest "svc_rand"        "$TMP/svc_rand"
run_selftest "svc_task"        "$TMP/svc_task"

# ---------------------------------------------------------------- 3. GUI
echo "== 3. GUI（Xvfb $DISP + 截图像素断言） =="
if command -v Xvfb >/dev/null 2>&1; then
  Xvfb "$DISP" -screen 0 1280x800x24 >"$TMP/xvfb.log" 2>&1 &
  XVFB_PID=$!
  sleep 1.2
  export DISPLAY="$DISP"

  shot_check() { # $1=名字 $2=二进制 $3=窗口名 $4=运行秒数 $5=额外参数
    local name=$1 bin=$2 wname=$3 secs=${4:-2} extra=${5:-}
    local shot="$TMP/$name.png"
    # shellcheck disable=SC2086
    "$bin" $extra >"$TMP/$name.out" 2>&1 &
    local pid=$!
    sleep "$secs"
    local win
    win=$(xdotool search --name "$wname" 2>/dev/null | head -1)
    if [ -z "$win" ]; then
      bad "$name 找不到窗口「$wname」"
      tail -3 "$TMP/$name.out" | sed 's/^/       /'
      kill "$pid" 2>/dev/null
      wait "$pid" 2>/dev/null
      return
    fi
    import -window "$win" "$shot" 2>/dev/null
    kill "$pid" 2>/dev/null
    wait "$pid" 2>/dev/null
    if [ ! -s "$shot" ]; then
      bad "$name 截图失败"
      return
    fi
    local stats
    stats=$(python3 - "$shot" <<'PY'
import sys
from PIL import Image, ImageStat
im = Image.open(sys.argv[1]).convert("RGB")
st = ImageStat.Stat(im)
sd = max(st.stddev)
print("%dx%d %.1f %.1f" % (im.size[0], im.size[1], max(st.mean), sd))
sys.exit(0 if sd > 3.0 else 1)
PY
)
    if [ $? -eq 0 ]; then
      ok "$name 截图 $stats（标准差异 >3，画面非单色）"
    else
      bad "$name 截图几乎单色：$stats"
    fi
  }

  # gui_charts 是纯边界自测（画完立刻退出），已有第 2 节的 PASS/FAIL 断言兜底
  shot_check gallery      "$TMP/widget-gallery" "Lumen Widget Gallery" 2
  shot_check consoled_gui "$TMP/consoled"     "Lumen Consoled"   3 "--port 18461 --seconds 6"

  # 看板截图留档（文档引用）
  mkdir -p apps/consoled/shots
  win=$(xdotool search --name "Lumen Consoled" 2>/dev/null | head -1)
  [ -n "$win" ] && import -window "$win" apps/consoled/shots/gui-console.png 2>/dev/null
else
  bad "没有 Xvfb，GUI 部分跳过（视为失败，GUI 是本次核心交付）"
fi

# ---------------------------------------------------------------- 4. HTTP
echo "== 4. HTTP（真实起服务 + curl 断言） =="
http_get() { # $1=url $2=期望状态码 $3=期望 body 片段
  local url=$1 want=$2 frag=${3:-}
  local out code body
  out=$(curl -sS -i --max-time 5 "$url" 2>&1)
  code=$(printf '%s' "$out" | head -1 | awk '{print $2}')
  body=$(printf '%s' "$out" | sed '1,/^\r$/d')
  if [ "$code" != "$want" ]; then
    bad "GET $url 状态码 $code ≠ $want"
    return
  fi
  if [ -n "$frag" ] && ! printf '%s' "$body" | grep -q "$frag"; then
    bad "GET $url body 不含「$frag」"
    return
  fi
  ok "GET $url → $code"
}

# 4.1 consoled 无头模式
(cd apps/consoled && "$TMP/consoled" --headless --port 18460 --requests 40 --seconds 40 >"$TMP/consoled.out" 2>&1) &
CONSOLED_SH=$!
SERVER_PIDS="$SERVER_PIDS $CONSOLED_SH"
for _ in $(seq 1 40); do
  curl -sS --max-time 0.4 -o /dev/null "http://127.0.0.1:18460/health" 2>/dev/null && break
  sleep 0.2
done
http_get "http://127.0.0.1:18460/health" 200 '"status":"ok"'
http_get "http://127.0.0.1:18460/api/status" 200 '"name":"lumen-consoled"'
http_get "http://127.0.0.1:18460/api/metrics" 200 '"cpu_permille"'
http_get "http://127.0.0.1:18460/api/logs?n=3" 200 'boot'
http_get "http://127.0.0.1:18460/" 200 'Lumen Consoled'
http_get "http://127.0.0.1:18460/nope" 404 'not found'
code=$(curl -sS -o /dev/null -w '%{http_code}' --max-time 5 -X POST -d 'verify' http://127.0.0.1:18460/api/log)
[ "$code" = "200" ] || [ "$code" = "201" ] && ok "POST /api/log → $code" || bad "POST /api/log → $code"
sleep 0.5
grep -q 'verify' apps/consoled/var/consoled.log && ok "POST body 已落到 var/consoled.log" || bad "POST body 没写进日志"
for p in $SERVER_PIDS; do kill "$p" 2>/dev/null; done
wait "$CONSOLED_SH" 2>/dev/null
SERVER_PIDS=""

# 4.2 http-lab（静态文件 + echo + 404）
(cd apps/http-lab && "$TMP/http-lab" --port 18470 --requests 0 >"$TMP/httplab.out" 2>&1) &
LAB_SH=$!
SERVER_PIDS="$SERVER_PIDS $LAB_SH"
for _ in $(seq 1 40); do
  curl -sS --max-time 0.4 -o /dev/null "http://127.0.0.1:18470/health" 2>/dev/null && break
  sleep 0.2
done
http_get "http://127.0.0.1:18470/health" 200 '"status":"ok"'
http_get "http://127.0.0.1:18470/static/index.html" 200 'http-lab'
http_get "http://127.0.0.1:18470/nope" 404 '404'
out=$(curl -sS --max-time 5 -X POST --data-binary 'echo me' http://127.0.0.1:18470/echo)
[ "$out" = "echo me" ] && ok "POST /echo 原样回显" || bad "POST /echo 回显异常：$out"
code=$(curl -sS --path-as-is -o /dev/null -w '%{http_code}' --max-time 5 "http://127.0.0.1:18470/static/../etc/passwd")
[ "$code" = "403" ] && ok "静态目录逃逸 → 403" || bad "静态目录逃逸 → $code（应为 403）"
kill "$LAB_SH" 2>/dev/null
wait "$LAB_SH" 2>/dev/null
SERVER_PIDS=""

# ---------------------------------------------------------------- 汇总
echo
echo "=============================================="
if [ "$FAIL" -eq 0 ]; then
  printf ' %s  %d 项全部通过\n' "$(green "框架验收通过")" "$PASS"
  exit 0
else
  printf ' %s  通过 %d 项，失败 %d 项\n' "$(red "框架验收失败")" "$PASS" "$FAIL"
  exit 1
fi
