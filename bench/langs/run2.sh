#!/bin/bash
# 内部自计时：每个程序跑 3 次，取各自报告的最小毫秒
set -u
cd "$(dirname "$0")"
LUMEN=../../lumen/target/debug/lumen
T=timed

pick() { sort -n | head -1; }

for f in fib loop sieve arr; do
  c=$(for _ in 1 2 3; do $T/$f.c.bin | awk '{print $2}'; done | pick)
  cpp=$(for _ in 1 2 3; do $T/$f.cpp.bin | awk '{print $2}'; done | pick)
  rs=$(for _ in 1 2 3; do $T/$f.rs.bin | awk '{print $2}'; done | pick)
  go=$(for _ in 1 2 3; do $T/$f.go.bin | awk '{print $2}'; done | pick)
  js=$(for _ in 1 2 3; do node $T/$f.js | awk '{print $2}'; done | pick)
  ts=$(for _ in 1 2 3; do node $T/js/$f.js | awk '{print $2}'; done | pick)
  py=$(for _ in 1 2 3; do python3 $T/$f.py | awk '{print $2}'; done | pick)
  lua=$(for _ in 1 2 3; do lua $T/$f.lua | awk '{print $2}'; done | pick)
  # Lumen 无时钟内建：外部计时（3 次最小）扣空程序基线
  lmrun=$(for _ in 1 2 3; do
    s=$(date +%s%N); ./$f.lm.bin >/dev/null; e=$(date +%s%N)
    echo $(( (e - s) / 1000000 ))
  done | pick)
  lm=$(( lmrun - 9 ))
  echo "RES	$f	c	$c"
  echo "RES	$f	cpp	$cpp"
  echo "RES	$f	rs	$rs"
  echo "RES	$f	go	$go"
  echo "RES	$f	js	$js"
  echo "RES	$f	ts	$ts"
  echo "RES	$f	py	$py"
  echo "RES	$f	lua	$lua"
  echo "RES	$f	lm	$lm"
done
