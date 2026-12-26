#!/bin/bash
# Wave-14 护栏复核的同机 A/B：v0.16.0（tag）vs 合并树（v0.17.0）
# 为什么做：本轮 guard.sh 在 float(+53.0%) / matmul(+32.3%) 上报红，但同时报
#   「机器状态与基线不可比」——基线录在 Xeon Platinum 8457C（steal 412），
#   今天这台是 Xeon 6986P-C（steal 6011）。按 dev/ORG.md 纪律，先同机 A/B，
#   证明「本轮代码零回归」之后才允许谈基线过不过时。
# 做法：两个编译器各编九个内核 → 交替跑 5 轮 → 每内核取中位数比较。
# 前置：/tmp/tgt-v0160/release/lumen（v0.16.0 编译器，CARGO_TARGET_DIR 独立构建）
set -u
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
cd "$ROOT" || exit 2
OLD=/tmp/tgt-v0160/release/lumen
NEW="$ROOT/lumen/target/release/lumen"
W=/tmp/ab14
mkdir -p "$W"
for k in fib loop sieve arr float map sort struct matmul; do
  "$NEW" build bench/v2/$k.lm -o "$W/$k.new" >/dev/null 2>&1 || echo "NEW FAIL $k"
  "$OLD" build bench/v2/$k.lm -o "$W/$k.old" >/dev/null 2>&1 || echo "OLD FAIL $k"
done
: > "$W/raw.txt"
for round in 1 2 3 4 5; do
  for k in fib loop sieve arr float map sort struct matmul; do
    o=$("$W/$k.old" 2>/dev/null | awk '{print $NF}')
    n=$("$W/$k.new" 2>/dev/null | awk '{print $NF}')
    echo "$k $round $o $n" >> "$W/raw.txt"
  done
done
python3 - "$W/raw.txt" <<'PY'
import statistics, collections, sys
d = collections.defaultdict(lambda: ([], []))
for line in open(sys.argv[1]):
    k, r, o, n = line.split()
    d[k][0].append(float(o)); d[k][1].append(float(n))
print(f"{'kernel':8} {'v0.16.0':>9} {'v0.17.0':>9} {'delta':>8}")
for k, (o, n) in d.items():
    mo, mn = statistics.median(o), statistics.median(n)
    print(f"{k:8} {mo:9.3f} {mn:9.3f} {100*(mn-mo)/mo:+7.1f}%")
PY
