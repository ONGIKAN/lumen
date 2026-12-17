#!/bin/bash
# 自举前端一致性检查：
#   用 lumen 编译 selfhost 的 lexer / parser，再让它们解析一批 .lm，
#   与 Rust 版前端逐行比对。任何一处不一致就算失败。
set -u
cd "$(dirname "$0")/.." || exit 1

LUMEN=./lumen/target/debug/lumen
OUT=/tmp/lumen_selfhost_check
mkdir -p "$OUT"

if [ ! -x "$LUMEN" ]; then
  echo "先构建编译器：cd lumen && cargo build"
  exit 1
fi

echo "== 构建自举前端"
$LUMEN build selfhost/lexer.lm  -o "$OUT/selflex"   >/dev/null || { echo "lexer 构建失败"; exit 1; }
$LUMEN build selfhost/parser.lm -o "$OUT/selfparse" >/dev/null || { echo "parser 构建失败"; exit 1; }

FILES="selfhost/lexer.lm selfhost/parser.lm $(ls examples/*.lm)"

fail=0
echo "== token 流对照"
for f in $FILES; do
  $LUMEN tokens "$f" > "$OUT/r.tok" 2>&1
  "$OUT/selflex" "$f" > "$OUT/l.tok" 2>&1
  if diff -q "$OUT/r.tok" "$OUT/l.tok" >/dev/null; then
    echo "  OK   $f  ($(head -1 "$OUT/r.tok"))"
  else
    echo "  DIFF $f"; diff "$OUT/r.tok" "$OUT/l.tok" | head -6; fail=1
  fi
done

echo "== 顶层结构对照"
for f in $FILES; do
  $LUMEN items "$f" > "$OUT/r.items" 2>&1
  "$OUT/selfparse" "$f" > "$OUT/l.items" 2>&1
  if diff -q "$OUT/r.items" "$OUT/l.items" >/dev/null; then
    echo "  OK   $f  ($(head -1 "$OUT/r.items"))"
  else
    echo "  DIFF $f"; diff "$OUT/r.items" "$OUT/l.items" | head -6; fail=1
  fi
done

echo
if [ $fail -eq 0 ]; then
  echo "全部一致：自举前端与 Rust 前端在这些文件上产生相同的 token 流与顶层结构。"
else
  echo "存在不一致，见上面的 diff。"
fi
exit $fail