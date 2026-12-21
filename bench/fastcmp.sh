#!/bin/bash
# typed slots（--fast）验证：正确性对拍 + 速度对比。
# 用法：bench/fastcmp.sh
set -u
cd "$(dirname "$0")/.." || exit 1
# 对拍二进制口径：优先 release 产物（与 scripts/package.sh 发布口径、verify-all 验收口径一致）；
# 只在 release 缺失时回退 debug。旧版硬编码 debug，release 产物从未进过双后端对拍。
LUMEN=""
for cand in ./lumen/target/release/lumen ./lumen/target/debug/lumen; do
  if [ -x "$cand" ]; then LUMEN="$cand"; break; fi
done
if [ -z "$LUMEN" ]; then
  echo "fastcmp.sh: 找不到 lumen 可执行文件（release / debug 都没有；先在 lumen/ 下 cargo build）" >&2
  exit 1
fi
echo "== 对拍二进制：$LUMEN"
TMP=/tmp/lumen_fastcmp
mkdir -p "$TMP"

echo "== 1 对拍：默认（typed slots）vs --legacy（boxed），输出必须逐字节一致"
ok=0; bad=""; skipped=0

# 按设计不可原生构建的 grammar fixtures（语法/类型 accept 测试，不是可运行程序）：
# 它们由 grammar-tests 的解析/类型检查链路覆盖，不进入原生构建双后端对拍；
# 跳过它们不是构建失败。名单只覆盖 grammar-tests/valid/；名单之外的用例
# 若原生构建失败，仍计入 bad（真实缺陷），不用 `|| continue` 吞掉。
# 格式：<fixture 名>:<不可构建原因>
SKIP_BUILD=(
  "v00_empty_program:空程序，无任何顶层项，没有可运行入口"
  "v03_extern:extern \"user32.dll\" 加 *void 参数；跨 FFI 仅支持 int/float/bool/string/void，本机原生后端不可链接"
  "v04_extern_fnptr:*void 参数跨 FFI 不支持；仅 extern 声明、无 main 入口"
  "v05_types:map/chan/future/shared 类型注解 fixture，无 main 入口"
  "v06_fn_type:本语言没有函数值，fn 类型取函数值原生后端不支持"
  "v17_empty_blocks:四种结构空块体 fixture，无 main 入口"
  "v29_import:import 引用的模块不在语料树目录内，语法测试不做模块解析"
)

for f in examples/*.lm tests/cases/*.lm grammar-tests/valid/*.lm bench/langs/*.lm bench/langs/timed/*.lm bench/mm.lm; do
  b=$(basename "$f" .lm)
  # tests/cases 里有故意越界的用例：默认档不查边界，两套后端的未定义行为
  # 不可能一致，所以这一组统一加 --safe，比的是"报错文案是否相同"。
  extra=""
  case "$f" in tests/cases/*) extra="--safe";; esac

  # 显式跳过名单（仅 grammar-tests/valid/）：按设计不可原生构建，跳过不是失败。
  skip_reason=""
  case "$f" in grammar-tests/valid/*)
    for entry in "${SKIP_BUILD[@]}"; do
      if [ "$b" = "${entry%%:*}" ]; then skip_reason="${entry#*:}"; break; fi
    done
  ;; esac
  if [ -n "$skip_reason" ]; then
    skipped=$((skipped+1))
    echo "   跳过 $b（按设计不可原生构建：$skip_reason）"
    continue
  fi

  if ! $LUMEN build "$f" -o "$TMP/${b}_a" $extra >/dev/null 2>&1; then
    bad="$bad $b(默认档构建失败)"; continue
  fi
  if ! $LUMEN build "$f" -o "$TMP/${b}_b" $extra --legacy >/dev/null 2>&1; then
    bad="$bad $b(--legacy 构建失败)"; continue
  fi
  a=$("$TMP/${b}_a" 2>&1 | tr -d '\0'); c=$("$TMP/${b}_b" 2>&1 | tr -d '\0')
  if [ "$a" = "$c" ]; then ok=$((ok+1)); else bad="$bad $b(输出不一致)"; fi
done
echo "   一致 $ok 个；跳过 $skipped 个（按设计不可原生构建）；问题:${bad:-无}"
if [ -n "$bad" ]; then
  echo "fastcmp.sh: 存在对拍问题，退出 1" >&2
  exit 1
fi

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
