#!/usr/bin/env bash
# Lumen 源码格式化闸门：只对手写源码作用域内的 .lm 逐个跑 `lumen fmt --check`，
# 列出需要格式化（或读取失败）的文件；任一不通过 exit 1，全部规范 exit 0。
#
# 用法：scripts/fmt-check.sh [仓库根]
#   仓库根：默认脚本所在目录的上一级（允许验收链从别的工作目录调）。
#
# 作用域（数组常量 SCOPE_GLOBS，以后要扩目录在这里加）：
#   - std/*.lm       标准库手写源码（pathspec 的 * 可跨目录，含 std/examples/*.lm）
#   - examples/*.lm  示例程序
#   - apps/*.lm      内置框架演示应用（含 apps/<app>/src/main.lm 等嵌套层）
#
# 明确排除的目录与理由：
#   - grammar-tests/**：invalid 夹具是故意写坏的语法样本，不能被格式化；
#   - stress/**：压测 / 畸形样本，不按规范格式维护；
#   - selfhost/**：compiler.lm 由 mk.py 生成；parser.lm / codegen_part.lm 改了要
#     重生成，手工格式化会污染自举固定点；
#   - bench/**：基准内核源码，另有自己的测量 / 校验口径，不归本闸门管；
#   - probe_*/、demo/、dev/、tests/：探针、演示、归档产物、测试夹具，不在手写源码作用域。
#
# 口径：
#   - 文件清单取 `git ls-files -z -- <作用域通配>`：只列被 git 跟踪的仓库内 .lm；
#     .work/、target/ 等本地产物本来就不被跟踪，自然不在清单里。
#   - 二进制固定取 `lumen/target/release/lumen`；不存在就报错退出，不自动构建
#     （避免和并行 agent 抢编译）。需要先在 lumen/ 下 `cargo build --release --offline`。
#   - `lumen fmt --check <file>` 退出码：0 已规范；1 需要格式化；2 读不到/IO 错误。
#     后两类都记为不通过，清单里分开标注。
#
# 负向自检（Wave-14 新增一步；Wave-15 再加两条；Wave-17 再加泛型 build 回归）：除上方正向判定外，在临时目录里造样本，用同一个二进制跑，分别断言：
#   1. 语法/词法坏掉的文件（未闭合字符串，对应 grammar-tests/invalid 的 E1001 夹具）
#      必须非零退出（判红）——若坏文件被判绿，说明闸门对语法坏掉的样本失明（P1 缺陷）。
#   2. 语法合法但格式不规范的文件（缩进多加一级、行内多余空格）必须非零退出（判红）
#      ——证明闸门真的在比较格式，而不是"只要能解析就放过"。
#   3. 0 字节空文件必须零退出（判绿）——空文件不是坏文件，不许误报。
#   4. 泛型声明样本先 `fmt` 再 `build`：格式化后必须仍能通过检查 / 编译，
#      证明闸门不会再把泛型 `<…>` 打碎成语法/类型错误。
# 任一自检失败必须让整个 fmt-check 失败（exit 1），不许只打警告。自检只在临时目录
# 里造样本，不接触仓库作用域内文件；临时目录用 mktemp -d 创建、EXIT 陷阱清理，不留垃圾。
#
# 退出码：0 全部规范且负向自测通过；1 有需要格式化/读取失败的文件，或负向自测未通过；
#         2 环境硬错误（缺 git / 缺二进制）。
set -uo pipefail

ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$ROOT" || { echo "fmt-check: 进不去 $ROOT" >&2; exit 2; }

LUMEN="$ROOT/lumen/target/release/lumen"
if [ ! -x "$LUMEN" ]; then
  echo "fmt-check: 找不到可执行文件 $LUMEN（请先在 lumen/ 下 cargo build --release --offline）；本脚本不自动构建" >&2
  exit 2
fi

if ! command -v git >/dev/null 2>&1; then
  echo "fmt-check: 缺少 git（列不出跟踪的 .lm 文件）" >&2
  exit 2
fi

# 作用域通配（git ls-files pathspec，* 跨目录匹配；新增检查目录在这里加一行）。
SCOPE_GLOBS=(
  'std/*.lm'
  'examples/*.lm'
  'apps/*.lm'
  'web/examples/*.lm'
)

# 逐文件检查。按 ORG 红线：`set -o pipefail` 下不用 `... | grep -q` 收前端可能早退的
# 管道；判定结果全部进数组，最后统一统计，输出走 stderr 留清单，统计行见末尾。
dirty_files=()   # 需要格式化（fmt --check 退出 1）
err_files=()     # 读取/IO 错误（fmt --check 退出 2）
total=0

while IFS= read -r -d '' f; do
  total=$((total + 1))
  out="$("$LUMEN" fmt --check "$f" 2>&1)"
  rc=$?
  if [ "$rc" -eq 0 ]; then
    continue
  elif [ "$rc" -eq 2 ]; then
    err_files+=("$f")
    echo "  ✗ $f（读取失败，退出码 2）" >&2
    echo "$out" >&2
  else
    dirty_files+=("$f")
    echo "  ✗ $f（需要格式化，退出码 $rc）" >&2
  fi
done < <(git ls-files -z -- "${SCOPE_GLOBS[@]}")

if [ "$total" -eq 0 ]; then
  echo "fmt-check: 作用域内 git 跟踪的 .lm 文件数为 0，无可检查对象" >&2
  exit 2
fi

# ---------- 负向自检（不改上方正向判定的作用域与口径；只在这里加样本与断言） ----------
SELFTEST_FAIL=0
SELFTEST_TMP="$(mktemp -d /tmp/lumen-fmt-selftest.XXXXXX)" || {
  echo "fmt-check: 负向自检临时目录创建失败（mktemp 不可用）" >&2
  exit 2
}
trap 'rm -rf "$SELFTEST_TMP"' EXIT

# 样本 1：确定解析失败的 .lm（未闭合字符串，对应 grammar-tests/invalid 的 E1001 夹具）。
cat > "$SELFTEST_TMP/bad.lm" <<'SELFTEST_EOF'
function main(): int
  local s = "abc;
  return 0
end
SELFTEST_EOF

st_out="$("$LUMEN" fmt --check "$SELFTEST_TMP/bad.lm" 2>&1)"
st_rc=$?
if [ "$st_rc" -ne 0 ]; then
  echo "负向自测通过：坏文件被判红（退出码 $st_rc）"
else
  echo "fmt-check: 负向自测失败：确定解析失败的文件被 \`lumen fmt --check\` 判为已规范（退出码 0），闸门对坏文件失明" >&2
  echo "  坏文件本次输出：" >&2
  echo "$st_out" >&2
  SELFTEST_FAIL=1
fi

# 样本 2：语法合法但格式不规范——函数体缩进多加一级（4 空格），行内声明后留多余空格。
# 断言闸门判红：若这类文件被判绿，说明闸门只做解析、不做格式比较（P1 缺陷的另一形态）。
cat > "$SELFTEST_TMP/misformat.lm" <<'SELFTEST_EOF'
function main(): int
    local  x: int = 42;
    return 0
end
SELFTEST_EOF

mf_out="$("$LUMEN" fmt --check "$SELFTEST_TMP/misformat.lm" 2>&1)"
mf_rc=$?
if [ "$mf_rc" -ne 0 ]; then
  echo "负向自测通过：语法合法但格式不规范的文件被判红（退出码 $mf_rc）"
else
  echo "fmt-check: 负向自测失败：可解析但格式不规范的文件被 \`lumen fmt --check\` 判为已规范（退出码 0），闸门只做解析不比较格式" >&2
  echo "  不规范文件本次输出：" >&2
  echo "$mf_out" >&2
  SELFTEST_FAIL=1
fi

# 样本 3：0 字节空文件。空文件不是坏文件，断言闸门判绿（退出码 0）；误报判红要拦下来。
: > "$SELFTEST_TMP/empty.lm"
em_out="$("$LUMEN" fmt --check "$SELFTEST_TMP/empty.lm" 2>&1)"
em_rc=$?
if [ "$em_rc" -eq 0 ]; then
  echo "负向自测通过：0 字节空文件被判绿（退出码 $em_rc）"
else
  echo "fmt-check: 负向自测失败：0 字节空文件被 \`lumen fmt --check\` 判为不规范（退出码 $em_rc），空文件被误报" >&2
  echo "  空文件本次输出：" >&2
  echo "$em_out" >&2
  SELFTEST_FAIL=1
fi

# 样本 4：泛型声明样本（grammar-tests/valid/v33_generic_skeleton.lm）。
# 先就地 `lumen fmt` 再 `lumen build`：格式化后必须仍能通过检查 / 编译，
# 证明闸门不会再把泛型 `<…>` 打碎成语法/类型错误（Wave-17 P2 回归）。
GEN_SRC="$ROOT/grammar-tests/valid/v33_generic_skeleton.lm"
GEN_FILE="$SELFTEST_TMP/generic.lm"
gf_rc=2
if [ ! -f "$GEN_SRC" ]; then
  echo "fmt-check: 负向自测失败：找不到泛型样本 $GEN_SRC" >&2
  SELFTEST_FAIL=1
else
  cp "$GEN_SRC" "$GEN_FILE"
  "$LUMEN" fmt "$GEN_FILE" >/dev/null 2>&1
  gf_out="$(cd "$SELFTEST_TMP" && "$LUMEN" build generic.lm -o generic-bin 2>&1)"
  gf_rc=$?
  if [ "$gf_rc" -eq 0 ]; then
    echo "负向自测通过：泛型样本格式化后 build 仍通过（退出码 $gf_rc）"
  else
    echo "fmt-check: 负向自测失败：泛型样本格式化后 build 未通过（退出码 $gf_rc），闸门可能打碎了泛型语义" >&2
    echo "  build 本次输出：" >&2
    echo "$gf_out" >&2
    SELFTEST_FAIL=1
  fi
fi

rm -rf "$SELFTEST_TMP"

if [ ${#dirty_files[@]} -ne 0 ] || [ ${#err_files[@]} -ne 0 ]; then
  echo "fmt-check: ${#dirty_files[@]}/$total 个需要格式化，${#err_files[@]} 个读取失败" >&2
  exit 1
fi

if [ "$SELFTEST_FAIL" -ne 0 ]; then
  echo "fmt-check: 负向自测未通过（见上方 stderr），闸门判定口径有缺陷" >&2
  exit 1
fi

echo "fmt-check: 全部通过（$total 个文件均已规范）"
echo "负向自测通过：坏文件判红（退出码 $st_rc）、不规范文件判红（退出码 $mf_rc）、空文件判绿（退出码 $em_rc）、泛型样本 build 通过（退出码 $gf_rc）"
exit 0
