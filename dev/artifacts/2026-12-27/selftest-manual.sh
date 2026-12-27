#!/usr/bin/env bash
# Wave-15 SYS：fmt-check.sh 新增两条自检的手动证据直连演示。
# 在临时目录造三类样本，直接用同一个 release 二进制跑 `lumen fmt --check`，
# 逐条贴退出码；不接触仓库作用域内文件。
#   样本 1 bad.lm      语法/词法坏（未闭合字符串）   期望 rc != 0（判红）
#   样本 2 misformat   语法合法但格式不规范          期望 rc != 0（判红）
#   样本 3 empty.lm    0 字节空文件                  期望 rc == 0（判绿）
set -u
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
LUMEN="$ROOT/lumen/target/release/lumen"
T="$(mktemp -d /tmp/lumen-fmt-manual.XXXXXX)" || exit 2
trap 'rm -rf "$T"' EXIT

printf 'function main(): int\n  local s = "abc;\n  return 0\nend\n' > "$T/bad.lm"
printf 'function main(): int\n    local  x: int = 42;\n    return 0\nend\n' > "$T/misformat.lm"
: > "$T/empty.lm"

FAIL=0
run() {
  local name="$1" file="$2" expect_rc="$3" out rc
  out="$("$LUMEN" fmt --check "$file" 2>&1)"
  rc=$?
  echo "[$name] 文件=$(basename "$file") 退出码=$rc 期望=$expect_rc"
  echo "  输出：$out"
  case "$expect_rc" in
    nonzero) [ "$rc" -ne 0 ] || { echo "  !! 期望判红，实际判绿"; FAIL=1; };;
    zero)    [ "$rc" -eq 0 ] || { echo "  !! 期望判绿，实际判红"; FAIL=1; };;
  esac
}

run bad "$T/bad.lm" nonzero
run misformat "$T/misformat.lm" nonzero
run empty "$T/empty.lm" zero

echo "手动演示汇总：FAIL=$FAIL"
exit "$FAIL"
