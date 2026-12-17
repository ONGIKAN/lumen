#!/bin/bash
# 每个 (语言, 基准) 跑 3 次取最小值；同时测每种语言的空程序启动开销
set -u
cd "$(dirname "$0")"
LUMEN=../../lumen/target/debug/lumen

best() {
  local b=999999999 d s e
  for _ in 1 2 3; do
    s=$(date +%s%N)
    "$@" >/dev/null 2>&1
    e=$(date +%s%N)
    d=$(( (e - s) / 1000000 ))
    [ "$d" -lt "$b" ] && b=$d
  done
  echo "$b"
}

echo "== 启动开销（ms）"
for lang in c cpp rs go js ts py lua lm lm-run; do
  case $lang in
    c) t=$(best ./hello.c.bin);;
    cpp) t=$(best ./hello.cpp.bin);;
    rs) t=$(best ./hello.rs.bin);;
    go) t=$(best ./hello.go.bin);;
    js) t=$(best node hello.js);;
    ts) t=$(best node ts_out/hello.js);;
    py) t=$(best python3 hello.py);;
    lua) t=$(best lua hello.lua);;
    lm) t=$(best ./hello.lm.bin);;
    lm-run) t=$(best $LUMEN run hello.lm);;
  esac
  echo "START	$lang	$t"
done

echo "== 各基准（ms，取 3 次最小）"
for f in fib loop sieve arr; do
  for lang in c cpp rs go js ts py lua lm lm-run; do
    case $lang in
      c) t=$(best ./$f.c.bin);;
      cpp) t=$(best ./$f.cpp.bin);;
      rs) t=$(best ./$f.rs.bin);;
      go) t=$(best ./$f.go.bin);;
      js) t=$(best node $f.js);;
      ts) t=$(best node ts_out/$f.js);;
      py) t=$(best python3 $f.py);;
      lua) t=$(best lua $f.lua);;
      lm) t=$(best ./$f.lm.bin);;
      lm-run) t=$(best $LUMEN run $f.lm);;
    esac
    echo "RUN	$f	$lang	$t"
  done
done
