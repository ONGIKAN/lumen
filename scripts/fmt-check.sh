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
# 负向自检（Wave-14 新增一步）：除上方正向判定外，再用一个确定解析失败的 .lm 走
# 同一个二进制，断言 `lumen fmt --check` 必须非零退出（判红）。若坏文件被判绿，
# 说明闸门对语法/词法坏掉的样本失明（P1 缺陷），自检失败必须让整个 fmt-check
# 失败（exit 1），不许只打警告。自检只在临时目录里造样本，不接触仓库作用域内文件；
# 临时目录用 mktemp -d 创建、EXIT 陷阱清理，不留垃圾。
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

# ---------- 负向自检（新增一步；不改上方正向判定的作用域与口径） ----------
# 背景：早期 `lumen fmt --check` 不对待格式化文件做词法/语法解析，坏文件与"本来就是
# 规范格式"不可区分，闸门对语法/词法坏掉的样本失明（P1 缺陷，表现为坏文件 exit 0）。
# 自检：临时目录里造一个确定解析失败的 .lm（未闭合字符串，对应 grammar-tests/invalid
# 的 E1001 夹具），用同一个二进制跑 `lumen fmt --check`，断言必须非零退出。
SELFTEST_FAIL=0
SELFTEST_TMP="$(mktemp -d /tmp/lumen-fmt-selftest.XXXXXX)" || {
  echo "fmt-check: 负向自检临时目录创建失败（mktemp 不可用）" >&2
  exit 2
}
trap 'rm -rf "$SELFTEST_TMP"' EXIT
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
rm -rf "$SELFTEST_TMP"

if [ ${#dirty_files[@]} -ne 0 ] || [ ${#err_files[@]} -ne 0 ]; then
  echo "fmt-check: ${#dirty_files[@]}/$total 个需要格式化，${#err_files[@]} 个读取失败" >&2
  exit 1
fi

if [ "$SELFTEST_FAIL" -ne 0 ]; then
  echo "fmt-check: 负向自测未通过（见上方 stderr），闸门对坏文件失明" >&2
  exit 1
fi

echo "fmt-check: 全部通过（$total 个文件均已规范）"
echo "负向自测通过：坏文件被判红（退出码 $st_rc）"
exit 0
