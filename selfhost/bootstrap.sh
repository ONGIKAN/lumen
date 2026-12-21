#!/bin/bash
# 自举验证：Rust 编译器 → lumenc1 → lumenc2 → lumenc3，检查固定点。
#
# 链条：
#   Rust lumen 编译 selfhost/compiler.lm  → C1 → cc → lumenc1
#   lumenc1    编译 selfhost/compiler.lm  → C2 → cc → lumenc2
#   lumenc2    编译 selfhost/compiler.lm  → C3      （C2 与 C3 必须逐字节相同）
set -u
cd "$(dirname "$0")/.." || exit 1

LUMEN=./lumen/target/debug/lumen
python3 selfhost/sync_rt.py >/dev/null || { echo "同步 rt.c 失败"; exit 1; }
OUT=/tmp/lumen_boot
mkdir -p "$OUT"
RT=selfhost/rt.c
SRC=selfhost/compiler.lm

if [ ! -x "$LUMEN" ]; then
  echo "先构建引导编译器：cd lumen && cargo build"
  exit 1
fi

echo "== 1  bootstrap：Rust 编译器 → lumenc1"
$LUMEN build "$SRC" -o "$OUT/lumenc1" >/dev/null || { echo "  Rust 编译 compiler.lm 失败"; exit 1; }
echo "   lumenc1 $(stat -c%s "$OUT/lumenc1") 字节"

echo "== 2  lumenc1 编译自己 → C2 → lumenc2"
"$OUT/lumenc1" "$SRC" > "$OUT/c1.c" || { echo "  lumenc1 生成 C 失败"; exit 1; }
cat "$RT" "$OUT/c1.c" > "$OUT/all1.c"
cc -std=c11 -O1 -w -pthread "$OUT/all1.c" -lm -o "$OUT/lumenc2" || { echo "  C1 编译失败"; exit 1; }
echo "   lumenc2 $(stat -c%s "$OUT/lumenc2") 字节"

echo "== 3  lumenc2 编译自己 → C3"
"$OUT/lumenc2" "$SRC" > "$OUT/c2.c" || { echo "  lumenc2 生成 C 失败"; exit 1; }

echo "== 4  固定点检查"
if diff -q "$OUT/c1.c" "$OUT/c2.c" >/dev/null; then
  echo "   C1 == C2，固定点成立（$(stat -c%s "$OUT/c1.c") 字节的 C）"
else
  echo "   C1 != C2，固定点不成立"
  diff "$OUT/c1.c" "$OUT/c2.c" | head -20
  exit 1
fi

echo "== 5  用 lumenc2 编译全部示例，与黄金输出对照"
fail=0
for f in examples/*.lm; do
  n=$(basename "$f" .lm)
  "$OUT/lumenc2" "$f" > "$OUT/$n.c" || { echo "   生成失败 $n"; fail=1; continue; }
  cat "$RT" "$OUT/$n.c" > "$OUT/$n.all.c"
  cc -std=c11 -O1 -w -pthread "$OUT/$n.all.c" -lm -o "$OUT/$n.exe" 2>/dev/null || { echo "   编译失败 $n"; fail=1; continue; }
  "$OUT/$n.exe" > "$OUT/$n.out" 2>&1
  if diff -q "$OUT/$n.out" "examples/expected/$n.out" >/dev/null; then
    echo "   OK   $n"
  else
    echo "   DIFF $n"; fail=1
  fi
done

echo
echo "== 6  框架内建冒烟：编译 gui/net/sys 探针，断言运行时符号并 cc 出二进制"
SMOKE=selfhost/fixtures/framework_smoke.lm
"$OUT/lumenc2" "$SMOKE" > "$OUT/framework_smoke.c" || { echo "   生成失败 framework_smoke"; fail=1; }
for sym in lm_sys_pid lm_sys_cwd lm_net_listen lm_net_close lm_gui_open lm_gui_clear lm_gui_text lm_gui_present lm_gui_close; do
  if ! grep -q "$sym" "$OUT/framework_smoke.c"; then
    echo "   缺运行时符号 $sym"; fail=1
  fi
done
for pre in lm_gui_ lm_net_ lm_sys_; do
  if ! grep -q "$pre" "$OUT/framework_smoke.c"; then
    echo "   缺少 $pre 前缀符号"; fail=1
  fi
done
if [ $fail -eq 0 ]; then
  cat "$RT" "$OUT/framework_smoke.c" > "$OUT/framework_smoke.all.c"
  cc -std=c11 -O1 -w -pthread "$OUT/framework_smoke.all.c" -lm -o "$OUT/framework_smoke.exe" 2>/dev/null || { echo "   编译失败 framework_smoke"; fail=1; }
fi
if [ $fail -eq 0 ]; then
  echo "   OK   framework_smoke（符号齐全，二进制已出；无头环境不执行）"
fi

echo
if [ $fail -eq 0 ]; then
  echo "自举成功：编译器由自己编译，且产出与原编译器完全一致。"
else
  echo "存在失败项。"
fi
exit $fail