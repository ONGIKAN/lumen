#!/bin/bash
# typed slots（--fast）验证：正确性对拍 + 速度对比。
# 用法：bench/fastcmp.sh
set -u
cd "$(dirname "$0")/.." || exit 1
LUMEN=./lumen/target/debug/lumen
TMP=/tmp/lumen_fastcmp
mkdir -p "$TMP"

echo "== 1 对拍：默认（typed slots）vs --legacy（boxed），输出必须逐字节一致"
ok=0; bad=""
for f in examples/*.lm tests/cases/*.lm grammar-tests/valid/*.lm bench/langs/*.lm bench/langs/timed/*.lm bench/mm.lm; do
  b=$(basename "$f" .lm)
  # tests/cases 里有故意越界的用例：默认档不查边界，两套后端的未定义行为
  # 不可能一致，所以这一组统一加 --safe，比的是"报错文案是否相同"。
  extra=""
  case "$f" in tests/cases/*) extra="--safe";; esac
  $LUMEN build "$f" -o "$TMP/${b}_a" $extra >/dev/null 2>&1 || continue
  if ! $LUMEN build "$f" -o "$TMP/${b}_b" $extra --legacy >/dev/null 2>&1; then
    bad="$bad $b(--legacy 构建失败)"; continue
  fi
  a=$("$TMP/${b}_a" 2>&1 | tr -d '\0'); c=$("$TMP/${b}_b" 2>&1 | tr -d '\0')
  if [ "$a" = "$c" ]; then ok=$((ok+1)); else bad="$bad $b(输出不一致)"; fi
done
echo "   一致 $ok 个；问题:${bad:-无}"

echo "== 2 速度（毫秒，外部计时 3 次取最小，扣除空程序基线）"
best() { b=999999; for _ in 1 2 3 4 5; do
  s=$(date +%s%N); "$@" >/dev/null 2>&1; e=$(date +%s%N); t=$(( (e-s)/1000000 ))
  [ "$t" -lt "$b" ] && b=$t; done; echo "$b"; }
$LUMEN build bench/langs/hello.lm -o "$TMP/hello" >/dev/null 2>&1
base=$(best "$TMP/hello")
echo "   空程序基线 ${base}ms"
printf "   %-8s %-10s %-10s\n" 内核 boxed 默认
for k in fib sieve arr; do
  $LUMEN build "bench/langs/$k.lm" -o "$TMP/${k}_d" --legacy >/dev/null 2>&1
  $LUMEN build "bench/langs/$k.lm" -o "$TMP/${k}_f" >/dev/null 2>&1
  d=$(best "$TMP/${k}_d"); f=$(best "$TMP/${k}_f")
  printf "   %-8s %-10s %-10s\n" "$k" "$((d-base))" "$((f-base))"
done
$LUMEN build bench/langs/timed/loop.lm -o "$TMP/loop_d" --legacy >/dev/null 2>&1
$LUMEN build bench/langs/timed/loop.lm -o "$TMP/loop_f" >/dev/null 2>&1
d=$(best "$TMP/loop_d"); f=$(best "$TMP/loop_f")
printf "   %-8s %-10s %-10s\n" loop "$((d-base))" "$((f-base))"
