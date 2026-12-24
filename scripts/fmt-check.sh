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
# 退出码：0 全部规范；1 有需要格式化或读取失败的文件；2 环境硬错误（缺 git / 缺二进制）。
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

if [ ${#dirty_files[@]} -eq 0 ] && [ ${#err_files[@]} -eq 0 ]; then
  echo "fmt-check: 全部通过（$total 个文件均已规范）"
  exit 0
fi

echo "fmt-check: ${#dirty_files[@]}/$total 个需要格式化，${#err_files[@]} 个读取失败" >&2
exit 1
