#!/bin/bash
# 文档 Liquid 闸门：仓库里的 .md 会被 GitHub Pages 的 Jekyll 当 Liquid 模板渲染，
# 里面出现 `{{` 就危险：
#   - 不闭合的 `{{{` 直接让构建失败（Liquid::SyntaxError，整站发不出去）
#   - 闭合的 `{{ ... }}` 会被当变量求值成空串，页面上静默少字
# 两者都是"报告写得越细越容易踩"的坑，所以在这里拦一道。
#
# 写 GitHub Actions 表达式、Go template、Vue 插值这类文本时，
# 把 `{{` 写成 `&#123;&#123;`、`}}` 写成 `&#125;&#125;`，渲染出来仍是原样。
#
# 用法：scripts/check-docs-liquid.sh [目录]（默认仓库根）
# 退出码：0 干净；1 有命中。
set -uo pipefail
ROOT="${1:-$(cd "$(dirname "$0")/.." && pwd)}"

cd "$ROOT" || { echo "check-docs-liquid: 进不去 $ROOT" >&2; exit 1; }

# 只看被 git 跟踪的 md；.work/ 之类的本地产物本来就不进仓库，也不该在 Pages 里
hits=$(git ls-files -z '*.md' | while IFS= read -r -d '' f; do
  # 逐行找，报 file:line，方便直接改
  awk -v f="$f" 'index($0, "{{") { printf "%s:%d:%s\n", f, NR, $0 }' "$f"
done)

if [ -n "$hits" ]; then
  echo "check-docs-liquid: 以下 .md 里有未转义的 '{{'，GitHub Pages 会用 Liquid 渲染它们：" >&2
  echo "$hits" >&2
  echo "" >&2
  echo "改法：把 {{ 写成 &#123;&#123;，}} 写成 &#125;&#125;（渲染后仍是原样文本）。" >&2
  exit 1
fi

echo "check-docs-liquid: 干净（所有 .md 无未转义 '{{'）"
