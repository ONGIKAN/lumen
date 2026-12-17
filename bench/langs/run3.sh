#!/bin/bash
# 全部基准：内部自计时，3 次取最小；Lumen 外部计时扣 9ms 基线
set -u
cd "$(dirname "$0")"
T=timed
pick() { sort -n | head -1; }

for f in fib loop sieve arr; do
  c=$(for _ in 1 2 3; do $T/$f.c.bin | awk '{print $NF}'; done | pick)
  cpp=$(for _ in 1 2 3; do $T/$f.cpp.bin | awk '{print $NF}'; done | pick)
  rs=$(for _ in 1 2 3; do $T/$f.rs.bin | awk '{print $NF}'; done | pick)
  go=$(for _ in 1 2 3; do $T/$f.go.bin | awk '{print $NF}'; done | pick)
  js=$(for _ in 1 2 3; do node $T/$f.js | awk '{print $NF}'; done | pick)
  ts=$(for _ in 1 2 3; do node $T/js/$f.js | awk '{print $NF}'; done | pick)
  py=$(for _ in 1 2 3; do python3 $T/$f.py | awk '{print $NF}'; done | pick)
  lua=$(for _ in 1 2 3; do lua $T/$f.lua | awk '{print $NF}'; done | pick)
  raw=$(for _ in 1 2 3; do
    s=$(date +%s%N); ./$f.lm.bin >/dev/null; e=$(date +%s%N)
    echo $(( (e - s) / 1000000 ))
  done | pick)
  lm=$(( raw - 9 ))
  for pair in "c:$c" "cpp:$cpp" "rs:$rs" "go:$go" "js:$js" "ts:$ts" "py:$py" "lua:$lua" "lm:$lm"; do
    echo "RES	$f	${pair%%:*}	${pair##*:}"
  done
done
