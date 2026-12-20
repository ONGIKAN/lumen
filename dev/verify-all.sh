#!/usr/bin/env bash
# 全量验收：任何一轮合并前必须全绿（dev/ORG.md 的硬性验收线）
# 用法：./dev/verify-all.sh [日志目录]
set -uo pipefail
export PATH=$HOME/.cargo/bin:$PATH

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LOGS="${1:-$ROOT/.work/logs}"
mkdir -p "$LOGS"
fail=0

run() { # run <名字> <命令...>
  local name="$1"; shift
  echo; echo "=== $name ==="
  local log="$LOGS/$name.log"
  if "$@" >"$log" 2>&1; then
    tail -4 "$log"
    echo "[PASS] $name"
  else
    echo "[FAIL] $name （日志：$log）"
    tail -20 "$log"
    fail=1
  fi
}

run cargo-build bash -c "cd '$ROOT/lumen' && cargo build --release --offline"
run cargo-test  bash -c "cd '$ROOT/lumen' && cargo test --offline"
run bootstrap   bash -c "cd '$ROOT' && ./selfhost/bootstrap.sh"
run verify      bash -c "cd '$ROOT' && FAST=1 ./verify.sh"
run fastcmp     bash -c "cd '$ROOT' && ./bench/fastcmp.sh"

# 框架层（v0.11.0）：GUI / HTTP / 基础服务。需要 Xvfb + xdotool + ImageMagick + Pillow，
# 缺依赖时脚本自己会判失败并说明缺哪个，不允许静默跳过。
if [ "${SKIP_FRAMEWORK:-0}" = "1" ]; then
  echo; echo "=== framework ==="
  echo "[SKIP] 框架验收被跳过（SKIP_FRAMEWORK=1）：GUI/HTTP 未验证，本轮无框架结论"
  echo "[SKIP] 框架验收被跳过（SKIP_FRAMEWORK=1）" > "$LOGS/framework.log"
else
  run framework bash -c "cd '$ROOT' && ./dev/verify-framework.sh"
fi

# 第六项：性能护栏（dev/ORG.md 验收线第六步）。
# 默认执行；SKIP_GUARD=1 时显式跳过并在输出里写明「护栏被跳过」，不许静默略过。
# 注意：跳过时不算通过，只表示本轮未做护栏检查；总判定里 guard 失败仍会拉红。
if [ "${SKIP_GUARD:-0}" = "1" ]; then
  echo; echo "=== guard ==="
  echo "[SKIP] 护栏被跳过（SKIP_GUARD=1）：未执行 ./bench/guard.sh，本轮无护栏结论"
  echo "[SKIP] 日志占位：$LOGS/guard.log"
  echo "[SKIP] 护栏被跳过（SKIP_GUARD=1，未执行 bench/guard.sh）" > "$LOGS/guard.log"
else
  run guard bash -c "cd '$ROOT' && ./bench/guard.sh"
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
