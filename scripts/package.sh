#!/bin/bash
# 发行打包：release 构建 → 汇总二进制与文档 → tar.gz + SHA256SUMS 落到 dist/。
#
# 版本号从 lumen/Cargo.toml 读取，不在脚本里手写死。
# 用法：scripts/package.sh
set -eu
cd "$(dirname "$0")/.."

# 1) 版本与目标三元组（rustc -vV 的 host 字段）
VERSION="$(awk -F'"' '/^version = / { print $2; exit }' lumen/Cargo.toml)"
TRIPLE="$(rustc -vV | awk '/^host:/ { print $2 }')"
NAME="lumen-${VERSION}-${TRIPLE}"
DIST="dist"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

echo "== cargo build --release"
( cd lumen && cargo build --release )

# 2) 汇总文件到暂存目录
STAGE_OUT="$STAGE/$NAME"
mkdir -p "$STAGE_OUT/docs" "$STAGE_OUT/examples" "$STAGE_OUT/demo" "$STAGE_OUT/std"

cp lumen/target/release/lumen "$STAGE_OUT/"
cp README.md LICENSE NOTICE "$STAGE_OUT/"
cp -r docs/. "$STAGE_OUT/docs/"
cp -r examples/. "$STAGE_OUT/examples/"
cp -r demo/. "$STAGE_OUT/demo/"
# 标准库（v0.4.0 起随发行包提供；漏了它发行包里的 import 会全断）
cp -r std/. "$STAGE_OUT/std/"

# 3) 打 tar.gz 并附 SHA256SUMS
mkdir -p "$DIST"
ARCHIVE="$DIST/$NAME.tar.gz"
echo "== 打包 $ARCHIVE"
tar -C "$STAGE" -czf "$ARCHIVE" "$NAME"

echo "== 生成 SHA256SUMS"
( cd "$DIST" && sha256sum "$(basename "$ARCHIVE")" > SHA256SUMS )
cat "$DIST/SHA256SUMS"

echo "产物：$ARCHIVE"
