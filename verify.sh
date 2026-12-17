#!/bin/bash
# 一键自检：构建编译器 → 跑全部示例（解释 + 编译两档）→ 与期望输出逐字节比对
# 用法：./verify.sh          （默认 release 构建，约 1–2 分钟）
#       FAST=1 ./verify.sh   （用已有 debug 产物，跳过构建）
set -u
cd "$(dirname "$0")" || exit 1

if [ "${FAST:-0}" = "1" ]; then
  L=./lumen/target/debug/lumen
  [ -x "$L" ] || { echo "没有 debug 产物，先跑 cargo build"; exit 1; }
else
  echo "== 构建（release）"
  ( cd lumen && cargo build --release ) || { echo "构建失败"; exit 1; }
  L=./lumen/target/release/lumen
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

echo
echo "== 版本"
"$L" version || exit 1

echo
echo "== 示例：解释档 vs 期望输出"
bad=0; n=0
for f in examples/*.lm; do
  b=$(basename "$f" .lm)
  exp="examples/expected/$b.out"
  [ -f "$exp" ] || continue
  n=$((n+1))
  if ! "$L" run "$f" > "$TMP/out" 2>"$TMP/err"; then
    echo "   FAIL $b（解释执行失败）"; sed -n '1,3p' "$TMP/err"; bad=$((bad+1)); continue
  fi
  if ! diff -q "$exp" "$TMP/out" >/dev/null; then
    echo "   FAIL $b（输出与期望不一致）"; bad=$((bad+1))
  fi
done
echo "   $((n-bad))/$n 通过"

echo
echo "== 示例：编译档 vs 期望输出"
bad2=0; n2=0
for f in examples/*.lm; do
  b=$(basename "$f" .lm)
  exp="examples/expected/$b.out"
  [ -f "$exp" ] || continue
  n2=$((n2+1))
  if ! "$L" build "$f" -o "$TMP/$b" >/dev/null 2>"$TMP/err"; then
    echo "   FAIL $b（C 编译失败）"; sed -n '1,3p' "$TMP/err"; bad2=$((bad2+1)); continue
  fi
  if ! "$TMP/$b" > "$TMP/out2" 2>"$TMP/err"; then
    echo "   FAIL $b（运行失败）"; sed -n '1,3p' "$TMP/err"; bad2=$((bad2+1)); continue
  fi
  if ! diff -q "$exp" "$TMP/out2" >/dev/null; then
    echo "   FAIL $b（输出与期望不一致）"; bad2=$((bad2+1))
  fi
done
echo "   $((n2-bad2))/$n2 通过"

echo
if [ "$bad" -eq 0 ] && [ "$bad2" -eq 0 ]; then
  echo "全部通过"
else
  echo "有失败项：解释档 $bad 个、编译档 $bad2 个"
  exit 1
fi