#!/bin/bash
# 发行打包：release 构建 → 汇总二进制与文档 → tar.gz + SHA256SUMS 落到 dist/。
#
# 版本号从 lumen/Cargo.toml 读取，不在脚本里手写死。
# 用法：
#   scripts/package.sh                # 正常打包（不校验 git tag）
#   scripts/package.sh --tag v0.5.0  # 额外校验：该 tag 必须存在于本地 git 仓库，否则报错退出
#
# 健壮性约定：
#   - 缺工具（cargo/rustc/tar/sha256sum）、缺必须随包发布的文件、包内缺关键条目，
#     都直接非零退出，不允许静默出包；
#   - 本脚本不调用 gh、不依赖 python3；联网与否取决于 cargo build（CI 联网，
#     本机离线请自行加 --offline 或在离线环境跑）；
#   - 产物按宿主三元组命名；代码生成里的 `-march=native` 由编译器侧决定，
#     本脚本只如实记录三元组，不做跨架构保证。
set -euo pipefail
cd "$(dirname "$0")/.."

TAG=""
while [ $# -gt 0 ]; do
  case "$1" in
    --tag) TAG="$2"; shift 2;;
    *) echo "package.sh: 未知参数 $1" >&2; exit 2;;
  esac
done

# ---------- 0) 前置工具检查：缺什么报什么，不让下游抛难懂的错 ----------
need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "package.sh: 缺少必需工具：$1" >&2
    exit 2
  fi
}
need cargo
need rustc
need tar
need sha256sum

# ---------- 1) 版本与目标三元组（rustc -vV 的 host 字段） ----------
VERSION="$(awk -F'"' '/^version = / { print $2; exit }' lumen/Cargo.toml)"
if [ -z "$VERSION" ]; then
  echo "package.sh: 无法从 lumen/Cargo.toml 解析 version" >&2
  exit 2
fi
TRIPLE="$(rustc -vV | awk '/^host:/ { print $2 }')"
if [ -z "$TRIPLE" ]; then
  echo "package.sh: 无法从 rustc -vV 解析 host 三元组" >&2
  exit 2
fi
NAME="lumen-${VERSION}-${TRIPLE}"
DIST="dist"

# 可选：校验 git tag 存在（发行打包时传 --tag）。tag 不存在直接失败，不静默出包。
if [ -n "$TAG" ]; then
  if ! command -v git >/dev/null 2>&1; then
    echo "package.sh: 要求校验 tag $TAG，但 git 不在 PATH" >&2
    exit 2
  fi
  if ! git rev-parse -q --verify "refs/tags/$TAG" >/dev/null 2>&1; then
    echo "package.sh: git tag 不存在：$TAG（本地仓库无此 tag，拒绝出包）" >&2
    exit 2
  fi
fi

# ---------- 2) 必须随包发布的源文件：先盘点，缺任一就报错 ----------
REQUIRED=(README.md LICENSE NOTICE docs examples demo std)
missing=()
for f in "${REQUIRED[@]}"; do
  [ -e "$f" ] || missing+=("$f")
done
if [ ${#missing[@]} -gt 0 ]; then
  echo "package.sh: 打包前缺少必需条目：${missing[*]}" >&2
  exit 2
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

echo "== cargo build --release"
( cd lumen && cargo build --release )

if [ ! -x lumen/target/release/lumen ]; then
  echo "package.sh: release 二进制不存在或不可执行：lumen/target/release/lumen" >&2
  exit 2
fi

# ---------- 3) 汇总文件到暂存目录 ----------
STAGE_OUT="$STAGE/$NAME"
mkdir -p "$STAGE_OUT/docs" "$STAGE_OUT/examples" "$STAGE_OUT/demo" "$STAGE_OUT/std"

cp lumen/target/release/lumen "$STAGE_OUT/"
cp README.md LICENSE NOTICE "$STAGE_OUT/"
cp -r docs/. "$STAGE_OUT/docs/"
cp -r examples/. "$STAGE_OUT/examples/"
cp -r demo/. "$STAGE_OUT/demo/"
# 标准库（v0.4.0 起随发行包提供；漏了它发行包里的 import 会全断）
cp -r std/. "$STAGE_OUT/std/"

# ---------- 4) 打 tar.gz 并附 SHA256SUMS ----------
mkdir -p "$DIST"
ARCHIVE="$DIST/$NAME.tar.gz"
echo "== 打包 $ARCHIVE"
tar -C "$STAGE" -czf "$ARCHIVE" "$NAME"

# 包内完整性复验：关键条目必须在归档里；缺任一即失败，不允许静默成功。
echo "== 复验包内关键条目"
REQUIRED_IN_PACKAGE=(
  "$NAME/lumen"
  "$NAME/README.md"
  "$NAME/LICENSE"
  "$NAME/NOTICE"
  "$NAME/std"
)
for entry in "${REQUIRED_IN_PACKAGE[@]}"; do
  if ! tar -tzf "$ARCHIVE" "$entry" >/dev/null 2>&1; then
    echo "package.sh: 归档缺少关键条目：$entry（$ARCHIVE）" >&2
    exit 2
  fi
done

echo "== 生成 SHA256SUMS"
( cd "$DIST" && sha256sum "$(basename "$ARCHIVE")" > SHA256SUMS )
# 校验和自复验：算出来的 sums 必须能被 sha256sum -c 解开
( cd "$DIST" && sha256sum -c SHA256SUMS )
cat "$DIST/SHA256SUMS"

echo "产物：$ARCHIVE"
