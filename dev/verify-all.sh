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

echo
if [ "$fail" -eq 0 ]; then echo "== 全量验收通过 =="; else echo "== 有失败项，见 $LOGS =="; fi
exit "$fail"
