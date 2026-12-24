#!/usr/bin/env bash
# 全量验收：任何一轮合并前必须全绿（dev/ORG.md 的硬性验收线）
# 用法：./dev/verify-all.sh [日志目录]
set -uo pipefail
# 自导 PATH：干净 shell / cron 环境 $HOME/.cargo/bin 可能不在 PATH（CARGO_HOME 优先）。
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.cargo/bin:$PATH"

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LOGS="${1:-$ROOT/.work/logs}"
mkdir -p "$LOGS"
fail=0

# ---------- 逐步计时与落盘（只记录，不改判定逻辑与退出码） ----------
# 每步记录墙钟耗时（毫秒精度，秒保留 3 位），跑完写
# dev/artifacts/<YYYY-MM-DD>/timings.json：
#   {date, generated_at, head, host{nproc,cpu_model,rustc},
#    steps:[{name,seconds,passed,skipped}], total_seconds}
# 同日多次跑覆盖同一个文件；generated_at 标注本次运行时刻。
# jq 缺失口径与 bench/guard.sh 一致：明确报警、不许静默跳过。这里只把 jq 用于
# 落盘后校验 JSON 可读性，缺失不阻断验收链（验收判定与退出码不变）。
DATE="$(date +%Y-%m-%d)"
ART_DIR="$ROOT/dev/artifacts/$DATE"
mkdir -p "$ART_DIR"
TIMINGS_JSON="$ART_DIR/timings.json"

JQ_OK=1
if ! command -v jq >/dev/null 2>&1; then
  echo "[warn] 缺少必需工具 jq：timings.json 仍会手写落盘，但无法用 jq 校验可读性；请安装 jq。" >&2
  JQ_OK=0
fi

STEP_NAMES=(); STEP_SECS=(); STEP_PASSED=(); STEP_SKIPPED=()
SCRIPT_START="$(date +%s.%N)"

record_step() { # record_step <名字> <秒> <passed 0/1> <skipped 0/1>
  STEP_NAMES+=("$1"); STEP_SECS+=("$2"); STEP_PASSED+=("$3"); STEP_SKIPPED+=("$4")
}

run() { # run <名字> <命令...>
  local name="$1"; shift
  echo; echo "=== $name ==="
  local log="$LOGS/$name.log"
  local t0 t1 secs
  t0="$(date +%s.%N)"
  if "$@" >"$log" 2>&1; then
    t1="$(date +%s.%N)"
    secs="$(awk -v a="$t1" -v b="$t0" 'BEGIN{printf "%.3f", a-b}')"
    tail -4 "$log"
    echo "[PASS] $name (${secs}s)"
    record_step "$name" "$secs" 1 0
  else
    t1="$(date +%s.%N)"
    secs="$(awk -v a="$t1" -v b="$t0" 'BEGIN{printf "%.3f", a-b}')"
    echo "[FAIL] $name （日志：$log，${secs}s）"
    tail -20 "$log"
    record_step "$name" "$secs" 0 0
    fail=1
  fi
}

# 第零项：文档 Liquid 闸门。仓库里的 .md 会被 GitHub Pages 的 Jekyll 渲染，
# 不闭合的 '{{{' 会让整站构建失败，闭合的 '{{ }}' 会被求值成空串。
# 这条不花时间（只读 git 跟踪的 md），放最前面，红了立刻知道是文档问题而不是代码问题。
run docs-liquid bash -c "cd '$ROOT' && ./scripts/check-docs-liquid.sh"

run cargo-build bash -c "cd '$ROOT/lumen' && cargo build --release --offline"
# 源码格式化闸门（Wave-13）：对手写源码作用域（std/examples/apps）内的 .lm 逐个跑
# `lumen fmt --check`，二进制来自上一步 cargo-build 的 release 产物；脚本自己不自动构建。
# 判定/退出码口径与既有步骤一致：非零即 fail，并按原样落 timings.json。
run fmt-check bash -c "cd '$ROOT' && ./scripts/fmt-check.sh"
# 测试口径与 dev/ORG.md 验收线一致：debug profile 跑单元/集成测试；
# debug 与 release 的测试等价性本轮已实测（两边均 107 passed / 0 failed，见报告实测表）。
run cargo-test  bash -c "cd '$ROOT/lumen' && cargo test --offline"
run bootstrap   bash -c "cd '$ROOT' && ./selfhost/bootstrap.sh"
# 端到端验收必须打在 release 产物上（与 scripts/package.sh 的发布口径一致）。
# 旧版这里用 FAST=1 走 debug 二进制：release 构建出来的产物从未被端到端验证，
# 形成「构建了 release、验收了 debug」的口径裂缝，现已纠正。
run verify      bash -c "cd '$ROOT' && ./verify.sh"
run fastcmp     bash -c "cd '$ROOT' && ./bench/fastcmp.sh"

# 框架层（v0.11.0）：GUI / HTTP / 基础服务。需要 Xvfb + xdotool + ImageMagick + Pillow，
# 缺依赖时脚本自己会判失败并说明缺哪个，不允许静默跳过。
if [ "${SKIP_FRAMEWORK:-0}" = "1" ]; then
  echo; echo "=== framework ==="
  echo "[SKIP] 框架验收被跳过（SKIP_FRAMEWORK=1）：GUI/HTTP 未验证，本轮无框架结论"
  echo "[SKIP] 框架验收被跳过（SKIP_FRAMEWORK=1）" > "$LOGS/framework.log"
  record_step framework 0 0 1
else
  run framework bash -c "cd '$ROOT' && ./dev/verify-framework.sh"
fi

# 第六项：性能护栏（dev/ORG.md 验收线第六步）。
# 默认执行；SKIP_GUARD=1 时显式跳过并在输出里写明「护栏被跳过」，不许静默略过。
# 注意：跳过时不算通过，只表示本轮未做护栏检查；总判定里 guard 失败仍会拉红。
# 护栏前先打印当前机器状态（loadavg + 带宽探针读数）：提示性，不阻断判定；
# 状态可比性判定由 bench/guard.sh 内部完成（见 bench/BENCH.md「机器状态指纹」一节）。
STATE_DIR="$(mktemp -d /tmp/lumen-state.XXXXXX)"
echo; echo "=== 机器状态（护栏前提示，不阻断判定） ==="
if "$ROOT/scripts/state-fingerprint.sh" "$STATE_DIR"; then
  :
else
  echo "[warn] 探针采集失败（不阻断护栏判定）"
fi
rm -rf "$STATE_DIR"
if [ "${SKIP_GUARD:-0}" = "1" ]; then
  echo; echo "=== guard ==="
  echo "[SKIP] 护栏被跳过（SKIP_GUARD=1）：未执行 ./bench/guard.sh，本轮无护栏结论"
  echo "[SKIP] 日志占位：$LOGS/guard.log"
  echo "[SKIP] 护栏被跳过（SKIP_GUARD=1，未执行 bench/guard.sh）" > "$LOGS/guard.log"
  record_step guard 0 0 1
else
  run guard bash -c "cd '$ROOT' && ./bench/guard.sh"
fi

# ---------- 落盘逐步计时 JSON（失败也写，留档本轮各步耗时） ----------
TOTAL_SECS="$(awk -v a="$(date +%s.%N)" -v b="$SCRIPT_START" 'BEGIN{printf "%.3f", a-b}')"
HEAD="$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
NPROC="$(nproc 2>/dev/null || echo 0)"
CPU_MODEL="$(grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2 | xargs)"
# rustc 版本：优先 rustc，取不到用 cargo 反推（同版本号发布）；host 指纹仅留档，不阻断判定。
RUSTC_VER="$(rustc --version 2>/dev/null | awk '{print $2}')"
[ -z "$RUSTC_VER" ] && RUSTC_VER="$(cargo --version 2>/dev/null | awk '{print $2}')"
GENERATED_AT="$(date +%Y-%m-%dT%H:%M:%S%:z)"

steps_json=""
for i in "${!STEP_NAMES[@]}"; do
  [ -n "$steps_json" ] && steps_json="$steps_json,"
  steps_json="$steps_json{\"name\":\"${STEP_NAMES[$i]}\",\"seconds\":${STEP_SECS[$i]},\"passed\":${STEP_PASSED[$i]},\"skipped\":${STEP_SKIPPED[$i]}}"
done

cat > "$TIMINGS_JSON" <<EOF
{
  "date": "$DATE",
  "generated_at": "$GENERATED_AT",
  "head": "$HEAD",
  "host": {
    "nproc": $NPROC,
    "cpu_model": "$CPU_MODEL",
    "rustc": "$RUSTC_VER"
  },
  "steps": [$steps_json],
  "total_seconds": $TOTAL_SECS
}
EOF

if [ "$JQ_OK" -eq 1 ]; then
  if jq -e . "$TIMINGS_JSON" >/dev/null 2>&1; then
    echo "== 逐步计时已落盘：$TIMINGS_JSON（总耗时 ${TOTAL_SECS}s）"
  else
    echo "[warn] timings.json 未通过 jq 解析校验：$TIMINGS_JSON" >&2
  fi
else
  echo "[warn] 未用 jq 校验 timings.json（缺 jq）：$TIMINGS_JSON" >&2
fi

echo
if [ "$fail" -eq 0 ]; then
  if [ "${SKIP_GUARD:-0}" = "1" ]; then
    echo "== 验收通过，但护栏被跳过（SKIP_GUARD=1）；全量验收前请补跑 ./bench/guard.sh"
  else
    echo "== 全量验收通过 =="
  fi
else
  echo "== 有失败项，见 $LOGS =="
fi
exit "$fail"
