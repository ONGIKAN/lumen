#!/bin/bash
# 交替对拍：C 与 Lumen 轮流跑，各自取最小，避免单侧噪声拉偏比值。
# 用法：N=7 R=3 bash duel.sh
set -u
cd "$(dirname "$0")"
N=${N:-10}
R=${R:-1}
for k in fib loop sieve arr float map sort struct matmul; do
  # 预热 5 轮再测：同一二进制前几次能慢 30%（冷页 + 升频），不预热比值没意义
  for w in 1 2 3 4 5; do ./"$k".c.bin >/dev/null; ./"$k".lm.bin >/dev/null; done
  bc=999999; bl=999999
  for r in $(seq "$R"); do
    for i in $(seq "$N"); do
      c=$(./"$k".c.bin | awk '{print $NF}')
      l=$(./"$k".lm.bin | awk '{print $NF}')
      bc=$(python3 -c "print(min($bc,$c))")
      bl=$(python3 -c "print(min($bl,$l))")
    done
  done
  python3 -c "print('DUEL %-7s c=%8.3f lm=%8.3f ratio=%.3f' % ('$k',$bc,$bl,$bl/$bc))"
done