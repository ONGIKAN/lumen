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

# 第零项：文档 Liquid 闸门。仓库里的 .md 会被 GitHub Pages 的 Jekyll 渲染，
# 不闭合的 '{{{' 会让整站构建失败，闭合的 '{{ }}' 会被求值成空串。
# 这条不花时间（只读 git 跟踪的 md），放最前面，红了立刻知道是文档问题而不是代码问题。
run docs-liquid bash -c "cd '$ROOT' && ./scripts/check-docs-liquid.sh"

run cargo-build bash -c "cd '$ROOT/lumen' && cargo build --release --offline"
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
