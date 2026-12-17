#!/bin/bash
# 统一基准：11 门语言 × 9 个内核，内部自计时，N 次取最小（ROUNDS，默认 5）
set -u
cd "$(dirname "$0")"
export LMBENCH_M=${LMBENCH_M:-1000}
N=${ROUNDS:-5}
pick() { sort -n | head -1; }
field() { awk '{print $1}'; }
ms() { awk '{print $NF}'; }

declare -A CMD=(
  [c]="./%s.c.bin" [cpp]="./%s.cpp.bin" [rs]="./%s.rs.bin" [go]="./%s.go.bin"
  [java]="/home/user/tmpgodot/jdk17/bin/java %s" [js]="node %s.js" [ts]="node %s" [py]="python3 %s.py" [rb]="ruby %s.rb"
  [php]="php %s.php" [lua]="lua %s.lua" [lm]="./%s.lm.bin"
)
declare -A EXT=(
  [c]=".c.bin" [cpp]=".cpp.bin" [rs]=".rs.bin" [go]=".go.bin" [java]="J"
  [js]=".js" [py]=".py" [rb]=".rb" [php]=".php" [lua]=".lua" [lm]=".lm.bin"
)
declare -A JN=([fib]=Fib [loop]=Loop [sieve]=Sieve [arr]=Arr [map]=Map [sort]=Sort [float]=Flt [struct]=Struct [matmul]=Matmul)
LANGS="c cpp rs go java js py rb php lua lm"

for k in fib loop sieve arr float map sort struct matmul; do
  for L in $LANGS; do
    if [ "$L" = java ]; then cmd="/home/user/tmpgodot/jdk17/bin/java ${JN[$k]}"; else
      f=$(printf "${CMD[$L]}" "$k"); cmd=$f
    fi
    best=""; cs=""
    for ((r=0;r<N;r++)); do
      out=$($cmd 2>/dev/null)
      [ -z "$out" ] && continue
      cs=$(echo "$out" | field)
      best=$( { echo "$best"; echo "$out" | ms; } | grep -v '^$' | pick )
    done
    echo -e "RES\t$k\t$L\t$cs\t$best"
  done
done
