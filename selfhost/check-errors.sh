#!/bin/bash
# 自举编译器负例断言：未定义函数 / 未知方法两类报错必须带调用点行号。
# 断言：退出码非 0；输出含（<file>:<行>）；行号与 fixture 头部注释标注的调用点行一致。
set -u
cd "$(dirname "$0")/.." || exit 1

OUT=/tmp/lumen_boot
LUMENC="$OUT/lumenc2"
if [ ! -x "$LUMENC" ]; then
  LUMENC=./lumen/target/debug/lumen
fi

fail=0
check() {
  local f="$1"; local expect="$2"
  local out rc
  out="$("$LUMENC" "$f" 2>&1)"; rc=$?
  if [ $rc -eq 0 ]; then
    echo "  FAIL $f：应当报错退出，实际退出码 0"; fail=1; return
  fi
  local pat="（${f}:${expect}）"
  if echo "$out" | grep -qF "$pat"; then
    echo "  OK   $f  退出码 $rc，含 $pat"
  else
    echo "  FAIL $f：输出未含 $pat"; echo "$out" | head -5; fail=1
  fi
}

check selfhost/fixtures/err_unknown_call.lm 4
check selfhost/fixtures/err_unknown_method.lm 5

echo
if [ $fail -eq 0 ]; then
  echo "负例断言全部通过：报错均带（file:line），行号与调用点一致。"
else
  echo "存在失败负例。"
fi
exit $fail
