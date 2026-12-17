#!/bin/bash
# 解释器档：lumen run，外部计时，扣空程序基线（2 次取最小）
set -u
cd "$(dirname "$0")"
L=/home/user/Doubao/chats/38459291799475202/lumen/target/debug/lumen
export LMBENCH_M=${LMBENCH_M:-1000}
t() { local s e; s=$(date +%s%N); "$@" >/dev/null 2>&1; e=$(date +%s%N); echo $(( (e - s) / 1000 )); }
base=99999999
for _ in 1 2 3; do v=$(t $L run base.lm); [ "$v" -lt "$base" ] && base=$v; done
echo -e "BASE\tinterp\t-\t-\t$base"
for k in fib loop sieve arr float map sort struct matmul; do
  best=""; cs=""
  for _ in 1 2; do
    s=$(date +%s%N); out=$(timeout 600 $L run run/${k}_run.lm 2>&1); e=$(date +%s%N)
    us=$(( (e - s) / 1000 ))
    cs=$(echo "$out" | tail -1 | awk '{print $1}')
    best=$( { echo "$best"; echo $((us - base)); } | grep -v '^$' | sort -n | head -1 )
  done
  echo -e "RES\t$k\tinterp\t$cs\t$best"
done
